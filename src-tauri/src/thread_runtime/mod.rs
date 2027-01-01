//! Each thread's live engine: launching one in the thread's worktree when a prompt needs it,
//! routing what it reports (events into the transcript, permission requests to approvals, tool
//! calls to whoever serves the host's tools), adding up its cost, reporting each turn's end once
//! with the engine it came from, and shutting down engines that sit idle. An engine shut down on
//! purpose (stopped, discarded, reaped or replaced) reports no end: whoever shut it down has
//! already settled its thread.

#[cfg(test)]
pub mod fake;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::{broadcast, mpsc, oneshot};

use crate::approvals::{ApprovalBroker, ApprovalDecision};
use crate::engines::prompt::Prompt;
use crate::engines::{
    AgentEvent, EngineCommand, EngineKind, EngineOptions, EngineOutput, Engines, HostToolCall,
    HostToolsConfig, LaunchConfig, PermissionAnswer, PermissionRequest, ThreadModels,
};
use crate::error::{Error, Result};
use crate::model::{ThreadStatus, WorkspaceLifecycle};
use crate::settings::Settings;
use crate::store::Store;
use crate::store::types::ThreadRow;
use crate::transcript::{HostEvent, Transcript, TranscriptEvent};
use crate::usage_log::{TurnEnding, TurnTally, UsageEvent};
use crate::workspaces::{WorkspaceRecord, Workspaces};

/// An engine's CLI sitting idle this long gives its memory back; the next prompt resumes it.
const IDLE_REAP_AFTER: Duration = Duration::from_secs(30 * 60);
const IDLE_REAP_TICK: Duration = Duration::from_secs(5 * 60);

/// A message for the host's tools from a thread's engine, waiting for its reply.
#[derive(Debug)]
pub struct HostRequest {
    /// The thread whose session sent it, so no tool argument can claim to be another.
    pub thread_id: String,
    pub call: HostToolCall,
}

/// The host's tools as a session is told them, for the settings it starts with and its thread.
pub type HostToolsFor = Arc<dyn Fn(&Settings, &ThreadRow) -> HostToolsConfig + Send + Sync>;

/// What a session is told about the workspace it runs in, for the thread it serves and whether it
/// resumes a saved session.
pub type BriefFor = Arc<dyn Fn(&WorkspaceRecord, &str, bool) -> SessionBrief + Send + Sync>;

/// What a session is told when it starts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionBrief {
    /// Added to the system prompt, so the session pays for it on every request.
    pub instructions: String,
    /// Put ahead of the session's first prompt only: for what matters to that one message, so
    /// later requests don't carry it.
    pub first_prompt_note: Option<String>,
}

/// A turn's end, or its engine's, as the engine that served the thread reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnd {
    pub thread_id: String,
    /// The launch it came from; see [`ThreadRuntime::is_current`].
    pub engine: u64,
    /// The turn was cancelled (paused or stopped) before it ended: the thread was already moved
    /// by whoever cancelled it.
    pub interrupted: bool,
    /// The engine already has a message it starts its next turn on.
    pub queued: bool,
}

/// Where an engine is in its turn, shared by its slot (which sends it prompts and cancels) and
/// its pump (which sees the turn end).
#[derive(Debug, Default)]
struct EngineTurn {
    /// Prompted, or reporting, since its last turn end.
    open: bool,
    /// Cancelled while open; the turn's end says so.
    interrupted: bool,
    /// What the open turn has done so far, for the usage log.
    tally: TurnTally,
    /// Set for an engine that reports taking each prompt in (`EngineKind::reports_prompts_taken`).
    tracks_takes: bool,
    /// What each prompt it hasn't taken yet stands for, oldest first: the queued messages (by
    /// seq) to land where the engine takes it, or nothing for one that started a turn.
    untaken: VecDeque<Vec<i64>>,
    /// Goes ahead of the next prompt, once; see [`SessionBrief::first_prompt_note`].
    first_prompt_note: Option<String>,
}

impl EngineTurn {
    /// Every queued message still waiting: none of them will be taken now.
    fn release(&mut self) -> Vec<i64> {
        self.untaken.drain(..).flatten().collect()
    }
}

#[derive(Clone)]
pub struct ThreadRuntime {
    engines: Arc<dyn Engines>,
    approvals: Arc<ApprovalBroker>,
    store: Store,
    transcript: Transcript,
    workspaces: Workspaces,
    host_tools: HostToolsFor,
    brief: BriefFor,
    host_requests: mpsc::UnboundedSender<HostRequest>,
    /// Taken once, by whoever serves the host's tools; requests wait in it until then.
    host_inbox: Arc<Mutex<Option<mpsc::UnboundedReceiver<HostRequest>>>>,
    ended: broadcast::Sender<TurnEnd>,
    threads: Arc<Mutex<HashMap<String, ThreadSlot>>>,
    /// Each thread's newest engine that nobody shut down, by launch number. Kept apart from
    /// `threads`, which forgets an engine once it has exited, so an engine that died on its own
    /// still counts as current until the next launch.
    current: Arc<Mutex<HashMap<String, u64>>>,
    launches: Arc<AtomicU64>,
    /// One per thread; see [`ThreadOp`].
    operations: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
}

/// A hold on one thread's engine. A thread's operations run one at a time, and only one holding
/// this launches, prompts, interrupts or shuts down its engine: two callers can't both launch a
/// CLI for the same session (the second would replace the first's and shut it down mid-prompt),
/// and nothing stops an engine still launching. `turn` takes it for each of its operations.
pub struct ThreadOp {
    thread_id: String,
    _held: tokio::sync::OwnedMutexGuard<()>,
}

impl ThreadOp {
    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }
}

struct ThreadSlot {
    commands: mpsc::UnboundedSender<EngineCommand>,
    turn: Arc<Mutex<EngineTurn>>,
    /// When anything last went to or came from the engine.
    last_active: Arc<Mutex<Instant>>,
    /// The CLI's process group, so quitting the app can take it down synchronously.
    pgid: Option<u32>,
    /// How long `stop` waits for the engine to go down, as its adapter says.
    stops_within: Duration,
}

impl ThreadSlot {
    fn touch(&self) {
        touch(&self.last_active);
    }

    fn quiet_for(&self, idle_for: Duration) -> bool {
        self.last_active
            .lock()
            .is_ok_and(|last_active| last_active.elapsed() >= idle_for)
    }
}

fn touch(last_active: &Mutex<Instant>) {
    if let Ok(mut last_active) = last_active.lock() {
        *last_active = Instant::now();
    }
}

pub struct RuntimeParts {
    pub engines: Arc<dyn Engines>,
    pub approvals: Arc<ApprovalBroker>,
    pub store: Store,
    pub transcript: Transcript,
    pub workspaces: Workspaces,
    pub host_tools: HostToolsFor,
    pub brief: BriefFor,
}

impl ThreadRuntime {
    pub fn new(parts: RuntimeParts) -> Self {
        let (host_requests, host_inbox) = mpsc::unbounded_channel();
        Self {
            engines: parts.engines,
            approvals: parts.approvals,
            store: parts.store,
            transcript: parts.transcript,
            workspaces: parts.workspaces,
            host_tools: parts.host_tools,
            brief: parts.brief,
            host_requests,
            host_inbox: Arc::new(Mutex::new(Some(host_inbox))),
            ended: broadcast::channel(64).0,
            threads: Arc::new(Mutex::new(HashMap::new())),
            current: Arc::new(Mutex::new(HashMap::new())),
            launches: Arc::new(AtomicU64::new(0)),
            operations: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Turns that just ended, or engines that exited mid-turn, once each. The open approvals of
    /// that engine are already cancelled; the thread's status is the listener's.
    pub fn turn_ends(&self) -> broadcast::Receiver<TurnEnd> {
        self.ended.subscribe()
    }

    /// Whether `engine` is the thread's newest launch and nobody has shut it down since. An end
    /// from any other engine is stale: the thread has moved on.
    pub fn is_current(&self, thread_id: &str, engine: u64) -> bool {
        is_current(&self.current, thread_id, engine)
    }

    /// The thread's current engine, made up if it never had one, for tests that report its
    /// turn's end themselves.
    #[cfg(test)]
    pub fn current_engine(&self, thread_id: &str) -> u64 {
        let mut current = self.current.lock().unwrap();
        *current
            .entry(thread_id.to_string())
            .or_insert_with(|| self.launches.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// The engines' messages for the host's tools. There is one server; it takes them once.
    pub fn take_host_requests(&self) -> Option<mpsc::UnboundedReceiver<HostRequest>> {
        self.host_inbox.lock().ok()?.take()
    }

    /// Whether a live engine serves the thread. An engine whose pump has ended (the CLI
    /// exited or its output broke) is dropped here, so the caller launches a fresh one that
    /// resumes the session instead of prompting into nothing.
    pub fn has_thread(&self, thread_id: &str) -> bool {
        let Ok(mut threads) = self.threads.lock() else {
            return false;
        };
        match threads.get(thread_id) {
            Some(slot) if slot.commands.is_closed() => {
                threads.remove(thread_id);
                false
            }
            // Whoever asks is about to use it. Under the same lock as the reaper, so an engine
            // that answers here can't be reaped before the prompt lands.
            Some(slot) => {
                slot.touch();
                true
            }
            None => false,
        }
    }

    /// Waits for the thread's other operations to finish; see [`ThreadOp`].
    pub async fn operation(&self, thread_id: &str) -> ThreadOp {
        let held = self.operation_lock(thread_id).lock_owned().await;
        ThreadOp {
            thread_id: thread_id.to_string(),
            _held: held,
        }
    }

    fn operation_lock(&self, thread_id: &str) -> Arc<tokio::sync::Mutex<()>> {
        crate::sync::lock(&self.operations)
            .entry(thread_id.to_string())
            .or_default()
            .clone()
    }

    /// Launches the thread's engine in its workspace unless one is running.
    pub async fn ensure(&self, op: &ThreadOp, workspace_id: &str) -> Result<()> {
        if self.has_thread(op.thread_id()) {
            return Ok(());
        }
        self.launch_in(op.thread_id(), workspace_id).await
    }

    /// Launches a new engine for the thread in its workspace's worktree, replacing any it has.
    pub async fn start(&self, op: &ThreadOp, workspace_id: &str) -> Result<()> {
        self.launch_in(op.thread_id(), workspace_id).await
    }

    /// A workspace being torn down launches nothing: teardown stops its engines once any launch
    /// already going has registered.
    async fn launch_in(&self, thread_id: &str, workspace_id: &str) -> Result<()> {
        let workspace = self.workspaces.get(workspace_id).await?;
        if workspace.status == WorkspaceLifecycle::TearingDown {
            return Err(Error::Workspace(format!(
                "workspace {workspace_id} is being torn down"
            )));
        }
        self.launch(thread_id, &workspace).await
    }

    async fn launch(&self, thread_id: &str, workspace: &WorkspaceRecord) -> Result<()> {
        let _ = self.shut_down(thread_id).await;
        let settings = Settings::load(&self.store);
        let thread = self
            .store
            .thread_by_id(thread_id)?
            .ok_or_else(|| Error::Engine(format!("unknown thread {thread_id}")))?;
        let resume = self.store.thread_session(thread_id)?;
        let engine = EngineKind::named(&thread.engine);
        let model = self.model_of(thread_id, engine).await?;
        let brief = (self.brief)(workspace, thread_id, resume.is_some());
        let config = LaunchConfig {
            engine,
            thread_id: thread_id.to_string(),
            cwd: workspace.worktree(),
            model,
            effort: self.store.thread_effort(thread_id)?,
            instructions: brief.instructions,
            resume,
            host_tools: Some((self.host_tools)(&settings, &thread)),
        };
        let last_active = Arc::new(Mutex::new(Instant::now()));
        let turn = Arc::new(Mutex::new(EngineTurn {
            tracks_takes: engine.reports_prompts_taken(),
            first_prompt_note: brief.first_prompt_note,
            ..EngineTurn::default()
        }));
        let engine = self.launches.fetch_add(1, Ordering::Relaxed) + 1;
        let (output, reported) = mpsc::unbounded_channel();
        let (launched, launch_settled) = oneshot::channel();
        let pump = Pump {
            thread_id: thread_id.to_string(),
            engine,
            current: self.current.clone(),
            turn: turn.clone(),
            store: self.store.clone(),
            transcript: self.transcript.clone(),
            approvals: self.approvals.clone(),
            host_requests: self.host_requests.clone(),
            ended: self.ended.clone(),
            last_active: last_active.clone(),
        };
        // Running before the launch returns: the engine's handshake can already call the host's
        // tools. A launch that fails drops `launched`, so the pump reports no end for it.
        tokio::spawn(pump.run(reported, launch_settled));
        let handle = self.engines.launch(config, output).await?;
        self.threads
            .lock()
            .map_err(|error| Error::Engine(error.to_string()))?
            .insert(
                thread_id.to_string(),
                ThreadSlot {
                    commands: handle.commands,
                    turn,
                    last_active,
                    pgid: handle.pgid,
                    stops_within: handle.stops_within,
                },
            );
        self.current
            .lock()
            .map_err(|error| Error::Engine(error.to_string()))?
            .insert(thread_id.to_string(), engine);
        let _ = launched.send(());
        Ok(())
    }

    /// What a thread on `engine` can pick from.
    pub async fn engine_options(&self, engine: EngineKind) -> EngineOptions {
        EngineOptions::of(engine)
    }

    async fn thread_options(&self, thread_id: &str) -> Result<EngineOptions> {
        let thread = self
            .store
            .thread_by_id(thread_id)?
            .ok_or_else(|| Error::Engine(format!("unknown thread {thread_id}")))?;
        Ok(self.engine_options(EngineKind::named(&thread.engine)).await)
    }

    pub async fn thread_models(&self, thread_id: &str) -> Result<ThreadModels> {
        let thread = self
            .store
            .thread_by_id(thread_id)?
            .ok_or_else(|| Error::Engine(format!("unknown thread {thread_id}")))?;
        let engine = EngineKind::named(&thread.engine);
        let options = self.engine_options(engine).await;
        let current = match self.store.thread_model(thread_id)? {
            Some(picked) => Some(crate::engines::models::named(&picked).to_string()),
            None => options.model(self.last_model(engine).as_deref()),
        };
        Ok(ThreadModels {
            options: options.models,
            current,
        })
    }

    /// What a new thread on `engine` can run on, and the model it starts on unless another is
    /// picked.
    pub async fn engine_models(&self, engine: EngineKind) -> ThreadModels {
        let options = self.engine_options(engine).await;
        ThreadModels {
            current: options.model(self.last_model(engine).as_deref()),
            options: options.models,
        }
    }

    /// The model the thread runs on. One that was never picked a model gets its engine's
    /// starting model here and keeps it, so the thread doesn't move when another is picked
    /// elsewhere. `None` only when the engine's models couldn't be listed.
    async fn model_of(&self, thread_id: &str, engine: EngineKind) -> Result<Option<String>> {
        if let Some(picked) = self.store.thread_model(thread_id)? {
            return Ok(Some(crate::engines::models::named(&picked).to_string()));
        }
        let options = self.engine_options(engine).await;
        let model = options.model(self.last_model(engine).as_deref());
        if let Some(model) = &model {
            self.store.set_thread_model(thread_id, Some(model))?;
        }
        Ok(model)
    }

    /// The model the user last picked for a thread on `engine`.
    fn last_model(&self, engine: EngineKind) -> Option<String> {
        self.store
            .get_setting(&last_model_key(engine))
            .ok()
            .flatten()
    }

    /// Remembers a model the user picked, for the next thread on `engine` to start on.
    pub fn picked_model(&self, engine: EngineKind, model: &str) -> Result<()> {
        self.store.set_setting(&last_model_key(engine), model)
    }

    pub fn set_thread_model(&self, thread_id: &str, model: Option<String>) -> Result<()> {
        self.store.set_thread_model(thread_id, model.as_deref())?;
        if self.has_thread(thread_id) {
            self.send(thread_id, EngineCommand::SetModel(model))?;
        }
        Ok(())
    }

    pub async fn thread_efforts(&self, thread_id: &str) -> Result<ThreadModels> {
        Ok(ThreadModels {
            options: self.thread_options(thread_id).await?.efforts,
            current: self.store.thread_effort(thread_id)?,
        })
    }

    pub fn set_thread_effort(&self, thread_id: &str, effort: Option<String>) -> Result<()> {
        self.store.set_thread_effort(thread_id, effort.as_deref())?;
        if self.has_thread(thread_id) {
            self.send(thread_id, EngineCommand::SetEffort(effort))?;
        }
        Ok(())
    }

    pub fn prompt(&self, op: &ThreadOp, prompt: impl Into<Prompt>) -> Result<()> {
        self.prompt_queued(op, prompt, Vec::new())
    }

    /// `prompt`, for a prompt that stands for the queued messages at `queued` (their seqs): once
    /// the engine takes it, the transcript says so (`HostEvent::PromptsLanded`).
    pub fn prompt_queued(
        &self,
        op: &ThreadOp,
        prompt: impl Into<Prompt>,
        queued: Vec<i64>,
    ) -> Result<()> {
        self.send_with(
            op.thread_id(),
            EngineCommand::Prompt(prompt.into()),
            |turn| {
                turn.open = true;
                turn.tally.start(crate::time::unix_ms());
                if turn.tracks_takes {
                    turn.untaken.push_back(queued);
                }
            },
        )
    }

    /// Whether the thread's engine says when it takes a prompt in, so one sent mid-turn can be
    /// held back in the timeline until it does.
    pub fn reports_takes(&self, thread_id: &str) -> bool {
        self.threads.lock().is_ok_and(|threads| {
            threads
                .get(thread_id)
                .is_some_and(|slot| slot.turn.lock().is_ok_and(|turn| turn.tracks_takes))
        })
    }

    /// Whether the thread's engine has been prompted, or reported, since its last turn end.
    pub fn in_turn(&self, thread_id: &str) -> bool {
        self.threads.lock().is_ok_and(|threads| {
            threads
                .get(thread_id)
                .is_some_and(|slot| slot.turn.lock().is_ok_and(|turn| turn.open))
        })
    }

    /// Closes the engine's turn as its pump does on a turn end, for tests that report the end
    /// themselves.
    #[cfg(test)]
    pub fn close_turn(&self, thread_id: &str) {
        if let Some(slot) = self.threads.lock().unwrap().get(thread_id) {
            slot.turn.lock().unwrap().open = false;
        }
    }

    /// Interrupts the engine's turn. If one is open, its end will say it was interrupted.
    /// Queued messages it hadn't taken in land here: whatever the engine does with them now,
    /// the timeline stops holding them back.
    pub fn cancel(&self, op: &ThreadOp) -> Result<()> {
        let mut released = Vec::new();
        self.send_with(op.thread_id(), EngineCommand::Cancel, |turn| {
            turn.interrupted |= turn.open;
            released = turn.release();
        })?;
        land(&self.transcript, op.thread_id(), released);
        Ok(())
    }

    /// Signals every live engine's process group, and everything the engines started. For app
    /// quit, which can't wait on the pumps' graceful shutdown; without it the CLIs' shells and
    /// servers outlive the app. Those run in sessions of their own, out of the groups' reach.
    pub fn kill_all(&self) {
        let Ok(threads) = self.threads.lock() else {
            return;
        };
        let roots: Vec<u32> = threads.values().filter_map(|slot| slot.pgid).collect();
        crate::process_tree::Family::of(&roots).signal(libc::SIGTERM);
        for slot in threads.values() {
            let Some(pgid) = slot.pgid.and_then(|pid| libc::pid_t::try_from(pid).ok()) else {
                continue;
            };
            if pgid > 0 {
                // SAFETY: killpg takes plain integers and has no memory-safety preconditions.
                unsafe {
                    libc::killpg(pgid, libc::SIGTERM);
                }
            }
        }
    }

    /// Shuts the engine down and waits, as long as its adapter says it takes, for it to go.
    pub async fn stop(&self, op: &ThreadOp) -> Result<()> {
        self.shut_down(op.thread_id()).await
    }

    async fn shut_down(&self, thread_id: &str) -> Result<()> {
        let commands = {
            let mut threads = self
                .threads
                .lock()
                .map_err(|error| Error::Engine(error.to_string()))?;
            self.dismiss(thread_id);
            threads
                .remove(thread_id)
                .map(|slot| (slot.commands, slot.stops_within))
        };
        if let Some((commands, stops_within)) = commands {
            let _ = commands.send(EngineCommand::Shutdown);
            let _ = tokio::time::timeout(stops_within, commands.closed()).await;
        }
        Ok(())
    }

    /// Shuts the engine down without waiting for it. The next prompt launches a new engine.
    pub fn discard(&self, op: &ThreadOp) -> Result<()> {
        let thread_id = op.thread_id();
        let slot = {
            let mut threads = self
                .threads
                .lock()
                .map_err(|error| Error::Engine(error.to_string()))?;
            self.dismiss(thread_id);
            threads.remove(thread_id)
        };
        if let Some(slot) = slot {
            let _ = slot.commands.send(EngineCommand::Shutdown);
        }
        Ok(())
    }

    pub fn spawn_idle_reaper(&self) {
        let runtime = self.clone();
        tauri::async_runtime::spawn(async move {
            let mut interval = tokio::time::interval(IDLE_REAP_TICK);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                runtime.reap_idle(IDLE_REAP_AFTER);
            }
        });
    }

    /// Shuts down engines nothing has touched for `idle_for`, returning their threads. Only one
    /// with a saved session goes, since that's what the next prompt resumes. A turn the engine is
    /// holding for background tasks keeps its thread running, and a paused one is paused, so
    /// neither reads as idle. A thread in the middle of an operation waits for the next tick.
    fn reap_idle(&self, idle_for: Duration) -> Vec<String> {
        // Which are quiet is read under the lock; whether they can go takes three store reads
        // each, which mustn't hold up every thread's prompts and sends meanwhile.
        let quiet: Vec<String> = {
            let Ok(threads) = self.threads.lock() else {
                return Vec::new();
            };
            threads
                .iter()
                .filter(|(_, slot)| slot.quiet_for(idle_for))
                .map(|(thread_id, _)| thread_id.clone())
                .collect()
        };
        let idle: Vec<String> = quiet
            .into_iter()
            .filter(|thread_id| self.can_reap(thread_id))
            .collect();
        let Ok(mut threads) = self.threads.lock() else {
            return Vec::new();
        };
        let mut reaped = Vec::new();
        for thread_id in idle {
            // Touched meanwhile (`has_thread` touches under this lock), or replaced: it stays.
            if !threads
                .get(&thread_id)
                .is_some_and(|slot| slot.quiet_for(idle_for))
            {
                continue;
            }
            let lock = self.operation_lock(&thread_id);
            let Ok(_held) = lock.try_lock() else {
                continue;
            };
            self.dismiss(&thread_id);
            if let Some(slot) = threads.remove(&thread_id) {
                let _ = slot.commands.send(EngineCommand::Shutdown);
            }
            reaped.push(thread_id);
        }
        reaped
    }

    fn can_reap(&self, thread_id: &str) -> bool {
        let resumable = self
            .store
            .thread_session(thread_id)
            .ok()
            .flatten()
            .is_some();
        let idle = self
            .store
            .thread_by_id(thread_id)
            .ok()
            .flatten()
            .is_some_and(|thread| thread.status == ThreadStatus::Idle);
        let unanswered = self
            .store
            .pending_approvals_for_thread(thread_id)
            .map_or(true, |approvals| !approvals.is_empty());
        resumable && idle && !unanswered
    }

    fn send(&self, thread_id: &str, command: EngineCommand) -> Result<()> {
        self.send_with(thread_id, command, |_| {})
    }

    /// Sends `command`, moving the engine's turn by `turn` once it's on its way.
    fn send_with(
        &self,
        thread_id: &str,
        command: EngineCommand,
        turn: impl FnOnce(&mut EngineTurn),
    ) -> Result<()> {
        let threads = self
            .threads
            .lock()
            .map_err(|error| Error::Engine(error.to_string()))?;
        let slot = threads
            .get(thread_id)
            .ok_or_else(|| Error::Engine(format!("no engine for thread {thread_id}")))?;
        slot.touch();
        let mut state = slot
            .turn
            .lock()
            .map_err(|error| Error::Engine(error.to_string()))?;
        let command = match command {
            EngineCommand::Prompt(mut prompt) if state.first_prompt_note.is_some() => {
                let note = state.first_prompt_note.take().unwrap_or_default();
                prompt.text = format!("{note}\n\n{}", prompt.text).trim_end().to_string();
                EngineCommand::Prompt(prompt)
            }
            command => command,
        };
        slot.commands
            .send(command)
            .map_err(|_| Error::Engine("engine process is gone".into()))?;
        turn(&mut state);
        Ok(())
    }

    /// The thread's engine is being shut down on purpose, so nothing it reports ends a turn.
    fn dismiss(&self, thread_id: &str) {
        if let Ok(mut current) = self.current.lock() {
            current.remove(thread_id);
        }
    }
}

/// Saves where queued messages landed, if any did.
fn land(transcript: &Transcript, thread_id: &str, message_seqs: Vec<i64>) {
    if message_seqs.is_empty() {
        return;
    }
    if let Err(error) = transcript.append(thread_id, HostEvent::PromptsLanded { message_seqs }) {
        log::warn!("saving where {thread_id}'s messages landed: {error}");
    }
}

fn is_current(current: &Mutex<HashMap<String, u64>>, thread_id: &str, engine: u64) -> bool {
    current
        .lock()
        .is_ok_and(|current| current.get(thread_id) == Some(&engine))
}

/// One engine's way out to the rest of the app, in the order it reported.
struct Pump {
    thread_id: String,
    engine: u64,
    current: Arc<Mutex<HashMap<String, u64>>>,
    turn: Arc<Mutex<EngineTurn>>,
    store: Store,
    transcript: Transcript,
    approvals: Arc<ApprovalBroker>,
    host_requests: mpsc::UnboundedSender<HostRequest>,
    ended: broadcast::Sender<TurnEnd>,
    last_active: Arc<Mutex<Instant>>,
}

impl Pump {
    async fn run(
        self,
        mut reported: mpsc::UnboundedReceiver<EngineOutput>,
        launch_settled: oneshot::Receiver<()>,
    ) {
        let mut launch = LaunchOutcome::Pending(launch_settled);
        let mut exited = false;
        while let Some(output) = reported.recv().await {
            touch(&self.last_active);
            match output {
                EngineOutput::Event(event) => self.event(event),
                EngineOutput::TurnEnded {
                    stop_reason,
                    error,
                    next_queued,
                } => self.turn_ended(stop_reason, error, next_queued),
                EngineOutput::PromptTaken => self.taken(),
                EngineOutput::Usage {
                    used_tokens,
                    context_size,
                    turn_cost_usd,
                    tokens,
                } => {
                    self.tally(|tally| {
                        tally.usage(used_tokens, context_size, turn_cost_usd, tokens);
                    });
                    self.usage(used_tokens, context_size, turn_cost_usd)
                }
                EngineOutput::Permission(request) => {
                    self.opened();
                    self.tally(|tally| tally.permission_requests += 1);
                    self.permission(request)
                }
                EngineOutput::HostTool(call) => self.host_tool(call),
                EngineOutput::Exited => {
                    exited = true;
                    if launch.succeeded().await {
                        self.exited();
                        self.gone();
                    }
                }
            }
        }
        // An engine whose output broke off without saying it exited waits on nothing either.
        if !exited && launch.succeeded().await {
            self.gone();
        }
    }

    fn event(&self, event: AgentEvent) {
        if let AgentEvent::SessionStarted { session_id } = &event
            && let Err(error) = self.store.set_thread_session(&self.thread_id, session_id)
        {
            log::warn!("saving {}'s session: {error}", self.thread_id);
        }
        self.opened();
        let now = crate::time::unix_ms();
        self.tally(|tally| match &event {
            AgentEvent::MessageChunk {
                role: crate::engines::MessageRole::Agent,
                ..
            } => tally.spoke(now),
            AgentEvent::ToolCall { id, role, .. } => tally.tool(id, role, now),
            _ => tally.start(now),
        });
        self.save(event);
    }

    /// Saved, so after a reload the thread still says how its turn ended. A turn that ends with
    /// nothing queued leaves nothing to take: what's still waiting lands with it.
    fn turn_ended(
        &self,
        stop_reason: crate::model::StopReason,
        error: Option<String>,
        next_queued: bool,
    ) {
        if !next_queued {
            self.release();
        }
        self.save(HostEvent::TurnEnd {
            stop_reason: stop_reason.clone(),
            error,
        });
        self.ended(next_queued, Some(stop_reason));
    }

    fn tally(&self, change: impl FnOnce(&mut TurnTally)) {
        if let Ok(mut turn) = self.turn.lock() {
            change(&mut turn.tally);
        }
    }

    /// The engine took in its oldest prompt; the messages it stands for land here.
    fn taken(&self) {
        let landed = self
            .turn
            .lock()
            .ok()
            .and_then(|mut turn| turn.untaken.pop_front())
            .unwrap_or_default();
        land(&self.transcript, &self.thread_id, landed);
    }

    fn release(&self) {
        let released = self
            .turn
            .lock()
            .map(|mut turn| turn.release())
            .unwrap_or_default();
        land(&self.transcript, &self.thread_id, released);
    }

    fn save(&self, event: impl Into<TranscriptEvent>) {
        if let Err(error) = self.transcript.append(&self.thread_id, event) {
            log::warn!("saving an event to {}: {error}", self.thread_id);
        }
    }

    /// Reporting means the engine is in a turn, whether or not it was prompted for it (a
    /// message queued behind the last turn starts the next by itself).
    fn opened(&self) {
        if let Ok(mut turn) = self.turn.lock() {
            turn.open = true;
        }
    }

    /// An engine that exits mid-turn of its own accord ends the turn there, so it's saved and a
    /// reload still ends the turn. Between turns, or shut down on purpose, it's only shown.
    fn exited(&self) {
        let open = self.turn.lock().is_ok_and(|turn| turn.open);
        if open && is_current(&self.current, &self.thread_id, self.engine) {
            self.save(HostEvent::EngineExited);
        } else {
            self.transcript
                .signal(&self.thread_id, HostEvent::EngineExited);
        }
    }

    /// The engine is gone. That ends its turn only if one was open: a turn that already
    /// reported its end (as a failed read does just before the output closes) ends once.
    fn gone(&self) {
        self.release();
        let open = self.turn.lock().is_ok_and(|turn| turn.open);
        if open {
            self.ended(false, None);
        } else {
            self.approvals.cancel_for_engine(self.engine);
        }
    }

    /// The engine stopped waiting on anything: its turn is over, or it is gone. Its open
    /// requests go either way; the end is reported only while it is the thread's current engine.
    /// `stop_reason` is `None` when the engine went away mid-turn.
    fn ended(&self, queued: bool, stop_reason: Option<crate::model::StopReason>) {
        let (interrupted, tally) = match self.turn.lock() {
            Ok(mut turn) => {
                turn.open = false;
                (
                    std::mem::take(&mut turn.interrupted),
                    std::mem::take(&mut turn.tally),
                )
            }
            Err(_) => (false, TurnTally::default()),
        };
        self.approvals.cancel_for_engine(self.engine);
        let current = is_current(&self.current, &self.thread_id, self.engine);
        let ending = TurnEnding {
            stop_reason,
            // An engine shut down on purpose was stopped by whoever shut it down.
            interrupted: interrupted || !current,
            queued,
        };
        if let Some(turn) = crate::usage_log::turn_record(
            &self.store,
            &self.thread_id,
            tally,
            ending,
            crate::time::unix_ms(),
        ) {
            crate::usage_log::record(&self.store, UsageEvent::TurnEnded(Box::new(turn)));
        }
        if current {
            let _ = self.ended.send(TurnEnd {
                thread_id: self.thread_id.clone(),
                engine: self.engine,
                interrupted,
                queued,
            });
        }
    }

    /// An engine that reports each turn's cost (Claude) has them added up across sessions; one
    /// that doesn't leaves the thread's total as it was.
    fn usage(&self, used_tokens: u64, context_size: u64, turn_cost_usd: Option<f64>) {
        let saved = match self.store.thread_by_id(&self.thread_id) {
            Ok(thread) => thread.and_then(|thread| thread.cost_usd),
            Err(error) => {
                log::warn!("reading {}'s cost: {error}", self.thread_id);
                None
            }
        };
        let cost_usd = match turn_cost_usd {
            Some(turn) => Some(saved.unwrap_or(0.0) + turn),
            None => saved,
        };
        let usage = HostEvent::Usage {
            used_tokens,
            context_size,
            cost_usd,
        };
        if let Err(error) = self.transcript.append(&self.thread_id, usage) {
            log::warn!("saving {}'s usage: {error}", self.thread_id);
        }
        if let Err(error) =
            self.store
                .set_thread_usage(&self.thread_id, used_tokens, context_size, cost_usd)
        {
            log::warn!("saving {}'s usage: {error}", self.thread_id);
        }
    }

    fn permission(&self, request: PermissionRequest) {
        let decided = self
            .approvals
            .request(&self.thread_id, self.engine, &request);
        let respond = request.respond;
        tokio::spawn(async move {
            // A closed channel means the request was cancelled: the turn it belonged to is over.
            if let Ok(decision) = decided.await {
                let _ = respond.send(answer(decision));
            }
        });
    }

    fn host_tool(&self, call: HostToolCall) {
        // With no server left the call is dropped, and the engine answers its tool with an error.
        let _ = self.host_requests.send(HostRequest {
            thread_id: self.thread_id.clone(),
            call,
        });
    }
}

/// Whether the engine a pump serves came up. One that never did had no turn to end: the launch's
/// caller gets its error instead.
enum LaunchOutcome {
    Pending(oneshot::Receiver<()>),
    Settled(bool),
}

impl LaunchOutcome {
    async fn succeeded(&mut self) -> bool {
        if let Self::Pending(settled) = self {
            *self = Self::Settled(settled.await.is_ok());
        }
        matches!(self, Self::Settled(true))
    }
}

fn answer(decision: ApprovalDecision) -> PermissionAnswer {
    match decision {
        ApprovalDecision::Approved => PermissionAnswer::Allow,
        ApprovalDecision::Denied { message } => PermissionAnswer::Deny { message },
        ApprovalDecision::Answered { answers } => PermissionAnswer::Answer { answers },
    }
}

#[cfg(test)]
mod tests;

/// Not one of `Settings`' fields: nothing in Settings shows it.
fn last_model_key(engine: EngineKind) -> String {
    format!("lastModel.{}", engine.name())
}
