//! The Codex adapter: one `codex app-server` per thread, spoken to over its JSON-RPC protocol
//! on stdin and stdout.
//!
//! Findings against Codex CLI 0.177:
//! - Messages are JSON-RPC without the `jsonrpc` field. `initialize` then an `initialized`
//!   notification come first; `experimentalApi` is what lets a thread carry `dynamicTools`.
//! - `codex app-server generate-ts --experimental --out <dir>` writes the whole protocol.
//! - A Cormux thread is one Codex thread: `thread/start`, or `thread/resume` with its id in a
//!   new process. A resumed thread keeps the dynamic tools it started with.
//! - `sandbox: "workspace-write"` confines a command to reading anywhere and writing under the
//!   thread's `cwd` and the temp directories, without the network. With
//!   `approvalPolicy: "on-request"` Codex runs what fits inside that unasked and asks to run
//!   the rest outside it, as `item/commandExecution/requestApproval` and
//!   `item/fileChange/requestApproval` requests the host answers; each carries a `reason`.
//! - A worktree's git metadata lives in the main checkout, outside the sandbox, so
//!   `git add` and `git commit` ask. So does anything that needs the network, after it has
//!   failed once inside the sandbox.
//! - The host's tools are dynamic tools: Codex calls one with an `item/tool/call` request on
//!   the same connection and never asks about it, so the ones that need approval are asked
//!   about here before they run.
//! - `turn/start` answers with the turn's id; `turn/completed` ends it with a status of
//!   `completed`, `interrupted` or `failed`. `turn/interrupt` needs the turn's id.
//! - A prompt sent mid-turn is `turn/steer`, which names the turn it expects to be running and
//!   fails with "no active turn to steer" once that turn is over.
//! - `model` and `effort` on `turn/start` hold for that turn and the ones after it. Nothing
//!   says "back to the default", so a session remembers the catalog's default (`model/list`).
//! - A subagent is a thread of its own, and its items arrive on this connection under its
//!   thread id.

mod map;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{RwLock, mpsc, oneshot};
use tokio::time::timeout;

use self::map::ToolUse;
use super::child::{ChildSpec, STOPS_WITHIN};
use super::detect::resolve_binary;
use super::events::{AgentEvent, EditVerb, EngineKind, MessageRole, ToolRole};
use super::models::ModelOption;
use super::prompt::Prompt;
use super::rpc::{Framing, Incoming, Rpc};
use super::{
    EngineCommand, EngineHandle, EngineOutput, Engines, HostToolsConfig, LaunchConfig, Launching,
    PermissionAnswer, PermissionRequest, TurnTokens, ask_host,
};
use crate::error::{Error, Result};
use crate::model::StopReason;
use crate::shell_env::ShellEnv;

/// How long the app server gets to start and open the thread.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(120);

/// Launches `codex app-server` from the login shell's PATH, in its environment.
pub struct CodexEngines {
    env: Arc<RwLock<ShellEnv>>,
}

impl CodexEngines {
    pub fn new(env: Arc<RwLock<ShellEnv>>) -> Self {
        Self { env }
    }
}

impl Engines for CodexEngines {
    fn launch(
        &self,
        config: LaunchConfig,
        output: mpsc::UnboundedSender<EngineOutput>,
    ) -> Launching<'_> {
        Box::pin(async move {
            let env = self.env.read().await.clone();
            let mut rpc = connect(&env, &config.thread_id, config.cwd.clone())?;
            let opened = timeout(HANDSHAKE_TIMEOUT, open(&mut rpc, &config, &output)).await;
            let session = match opened {
                Ok(Ok(opened)) => Session::new(rpc, opened, &config, output),
                Ok(Err(error)) => {
                    rpc.shutdown().await;
                    return Err(error);
                }
                Err(_) => {
                    rpc.shutdown().await;
                    return Err(Error::Engine("timed out waiting for Codex to start".into()));
                }
            };
            let pgid = session.rpc.pid();
            let (commands, received) = mpsc::unbounded_channel();
            tokio::spawn(session.run(received));
            Ok(EngineHandle {
                commands,
                pgid,
                stops_within: STOPS_WITHIN,
            })
        })
    }
}

fn connect(env: &ShellEnv, label: &str, cwd: PathBuf) -> Result<Rpc> {
    let name = EngineKind::Codex.binary();
    let spec = ChildSpec {
        name,
        label: label.to_string(),
        binary: resolve_binary(env, name).unwrap_or_else(|| PathBuf::from(name)),
        args: vec!["app-server".into()],
        cwd,
        env: (!env.vars().is_empty()).then(|| env.vars().clone()),
    };
    Rpc::spawn(spec, Framing::Bare)
}

async fn initialize(rpc: &mut Rpc) -> Result<()> {
    rpc.call(
        "initialize",
        json!({
            "clientInfo": { "name": "cormux", "title": "Cormux", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true, "requestAttestation": false },
        }),
    )
    .await?;
    rpc.notify("initialized", None).await
}

/// The models Codex offers, for the composer's picker.
pub async fn list_models(env: &ShellEnv) -> Result<Vec<ModelOption>> {
    let cwd = std::env::temp_dir();
    let mut rpc = connect(env, "models", cwd)?;
    let listed = timeout(Duration::from_secs(20), async {
        initialize(&mut rpc).await?;
        rpc.call("model/list", json!({})).await
    })
    .await;
    rpc.shutdown().await;
    let listed = listed.map_err(|_| Error::Engine("timed out listing Codex's models".into()))??;
    Ok(Catalog::from(&listed).options)
}

/// What `model/list` says: the picker's options, and the defaults a session goes back to.
#[derive(Debug, Default, PartialEq, Eq)]
struct Catalog {
    options: Vec<ModelOption>,
    default_model: Option<String>,
    /// Each model's own default effort.
    default_efforts: HashMap<String, String>,
}

impl Catalog {
    fn from(listed: &Value) -> Self {
        let mut catalog = Self::default();
        let models = listed.get("data").and_then(Value::as_array);
        for model in models.into_iter().flatten() {
            let field = |key: &str| model.get(key).and_then(Value::as_str);
            let Some(id) = field("id") else {
                continue;
            };
            if let Some(effort) = field("defaultReasoningEffort") {
                catalog.default_efforts.insert(id.into(), effort.into());
            }
            if model.get("isDefault").and_then(Value::as_bool) == Some(true) {
                catalog.default_model = Some(id.into());
            }
            if model.get("hidden").and_then(Value::as_bool) != Some(true) {
                catalog.options.push(ModelOption {
                    id: id.into(),
                    label: field("displayName").unwrap_or(id).into(),
                });
            }
        }
        catalog
    }
}

struct Opened {
    thread: String,
    catalog: Catalog,
}

/// The handshake, and the Codex thread the session serves: a new one, or the one to resume.
async fn open(
    rpc: &mut Rpc,
    config: &LaunchConfig,
    host: &mpsc::UnboundedSender<EngineOutput>,
) -> Result<Opened> {
    initialize(rpc).await?;
    // Only for going back to a default mid-session; a failure costs that and nothing else.
    let catalog = match rpc.call("model/list", json!({})).await {
        Ok(listed) => Catalog::from(&listed),
        Err(error) => {
            log::warn!("codex model list: {error}");
            Catalog::default()
        }
    };
    let mut brief = config.instructions.clone();
    if let Some(tools) = &config.host_tools
        && !tools.instructions.is_empty()
    {
        brief.push_str("\n\n");
        brief.push_str(&tools.instructions);
    }
    let mut params = json!({
        "cwd": config.cwd,
        "approvalPolicy": "on-request",
        "sandbox": "workspace-write",
        "developerInstructions": brief,
    });
    let opened = match &config.resume {
        Some(thread) => {
            params["threadId"] = json!(thread);
            params["excludeTurns"] = json!(true);
            rpc.call("thread/resume", params).await?
        }
        None => {
            if let Some(tools) = &config.host_tools {
                params["dynamicTools"] = json!(dynamic_tools(tools, host).await);
            }
            rpc.call("thread/start", params).await?
        }
    };
    let thread = opened
        .pointer("/thread/id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Engine("Codex opened a thread without an id".into()))?;
    Ok(Opened {
        thread: thread.to_string(),
        catalog,
    })
}

/// The host's tools as Codex takes them, minus the ones this session mustn't offer.
async fn dynamic_tools(
    tools: &HostToolsConfig,
    host: &mpsc::UnboundedSender<EngineOutput>,
) -> Vec<Value> {
    let listed = ask_host(
        host,
        tools.server_name.clone(),
        json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .await;
    let offered = listed.pointer("/result/tools").and_then(Value::as_array);
    offered
        .into_iter()
        .flatten()
        .filter(|tool| {
            let name = tool.get("name").and_then(Value::as_str).unwrap_or_default();
            !name.is_empty() && !tools.disallowed.iter().any(|off| off == name)
        })
        .map(|tool| {
            json!({
                "type": "function",
                "name": tool.get("name"),
                "description": tool.get("description").and_then(Value::as_str).unwrap_or_default(),
                "inputSchema": tool.get("inputSchema").cloned().unwrap_or_else(|| json!({ "type": "object" })),
            })
        })
        .collect()
}

/// Where the session is with Codex's turns.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Turn {
    Idle,
    /// `turn/start` is sent and its id isn't known yet.
    Starting,
    Active(String),
}

/// One of the host's own requests, waiting for Codex's answer.
enum Asked {
    TurnStart,
    /// A prompt sent into the turn that was running.
    Steer {
        prompt: Prompt,
        turn: String,
    },
    Other(&'static str),
}

/// A request from Codex that waits on the user.
enum Waiting {
    Approval,
    /// More access than the session has; granted as asked, or not at all.
    Access {
        asked: Value,
    },
    /// Questions, with the id Codex wants each one's answer under.
    Questions(Vec<(String, String)>),
    /// One of the host's tools that needs approval before it runs.
    HostTool {
        name: String,
        arguments: Value,
    },
}

struct Session {
    rpc: Rpc,
    output: mpsc::UnboundedSender<EngineOutput>,
    thread: String,
    host: Option<HostToolsConfig>,
    catalog: Catalog,
    model: Option<String>,
    effort: Option<String>,
    /// Whether the thread has been told its session id, which waits for the first turn.
    announced: bool,
    turn: Turn,
    /// Prompts no turn has taken yet.
    queued: Vec<Prompt>,
    /// Interrupt the turn as soon as its id is known.
    cancelling: bool,
    /// Cancelled: what's queued waits for the user's next prompt instead of starting a turn.
    held: bool,
    /// The running turn refused a prompt, so the rest wait for the next.
    steer_refused: bool,
    /// A turn's end said another follows, on prompts Codex hadn't answered for yet.
    owed: bool,
    asked: HashMap<u64, Asked>,
    /// Codex's requests waiting on the user, by the id their permission card carries.
    waiting: HashMap<String, (Value, Waiting)>,
    next_permission: u64,
    /// Tool calls in progress, for the approvals that name them only by id.
    items: HashMap<String, ToolUse>,
    /// Messages that streamed, so their completed item doesn't say them again.
    streamed: HashSet<String>,
    /// The message or thought the last chunk belonged to.
    speaking: Option<String>,
    usage: Option<(u64, u64)>,
    /// The session's running token total before the turn's first model call, and after its
    /// latest; see `map::spent`.
    spent: Option<(TurnTokens, TurnTokens)>,
}

/// Where the loop's own tasks report back: the user's answers, and the host's tool results.
type Answered = mpsc::UnboundedSender<(String, PermissionAnswer)>;
type Replied = mpsc::UnboundedSender<(Value, Value)>;

impl Session {
    fn new(
        rpc: Rpc,
        opened: Opened,
        config: &LaunchConfig,
        output: mpsc::UnboundedSender<EngineOutput>,
    ) -> Self {
        Self {
            rpc,
            output,
            thread: opened.thread,
            host: config.host_tools.clone(),
            catalog: opened.catalog,
            model: config.model.clone(),
            effort: config.effort.clone(),
            announced: false,
            turn: Turn::Idle,
            queued: Vec::new(),
            cancelling: false,
            held: false,
            steer_refused: false,
            owed: false,
            asked: HashMap::new(),
            waiting: HashMap::new(),
            next_permission: 0,
            items: HashMap::new(),
            streamed: HashSet::new(),
            speaking: None,
            usage: None,
            spent: None,
        }
    }

    /// One session's loop: commands in, Codex's messages out as engine-neutral output, in order.
    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<EngineCommand>) {
        // Answers come back off the loop, which has to keep reading while the host decides.
        let (answered, mut answers) = mpsc::unbounded_channel();
        let (replied, mut replies) = mpsc::unbounded_channel();
        loop {
            let step = tokio::select! {
                command = commands.recv() => match command {
                    Some(EngineCommand::Shutdown) | None => break,
                    Some(command) => self.command(command).await,
                },
                message = self.rpc.next() => match message {
                    Ok(Some(message)) => self.message(message, &answered, &replied).await,
                    Ok(None) => {
                        let _ = self.output.send(EngineOutput::Exited);
                        break;
                    }
                    Err(error) => Err(error),
                },
                Some((id, answer)) = answers.recv() => self.answered(&id, answer, &replied).await,
                Some((request, result)) = replies.recv() => self.rpc.respond(&request, result).await,
            };
            if let Err(error) = step {
                // Saved, so after a reload the thread still says why its turn ended.
                self.end_turn(StopReason::failed(None), Some(error.to_string()), false);
                break;
            }
        }
        self.rpc.shutdown().await;
    }

    async fn command(&mut self, command: EngineCommand) -> Result<()> {
        match command {
            EngineCommand::Prompt(prompt) => {
                self.held = false;
                self.queued.push(prompt);
                self.advance().await
            }
            EngineCommand::Cancel => {
                self.held = true;
                match &self.turn {
                    Turn::Active(turn) => {
                        let turn = turn.clone();
                        self.interrupt(&turn).await
                    }
                    Turn::Starting => {
                        self.cancelling = true;
                        Ok(())
                    }
                    Turn::Idle => Ok(()),
                }
            }
            EngineCommand::SetModel(model) => {
                self.model = model.or_else(|| self.catalog.default_model.clone());
                Ok(())
            }
            EngineCommand::SetEffort(effort) => {
                self.effort = effort.or_else(|| {
                    let model = self
                        .model
                        .as_ref()
                        .or(self.catalog.default_model.as_ref())?;
                    self.catalog.default_efforts.get(model).cloned()
                });
                Ok(())
            }
            EngineCommand::Shutdown => Ok(()),
        }
    }

    /// Gets queued prompts to Codex: into the running turn, or as a turn of their own.
    async fn advance(&mut self) -> Result<()> {
        if self.queued.is_empty() {
            return Ok(());
        }
        match &self.turn {
            Turn::Active(turn) if !self.steer_refused && !self.cancelling => {
                let turn = turn.clone();
                let prompt = Prompt::merge(std::mem::take(&mut self.queued));
                let params = json!({
                    "threadId": self.thread,
                    "expectedTurnId": turn,
                    "input": input(&prompt),
                });
                let id = self.rpc.request("turn/steer", params).await?;
                self.asked.insert(id, Asked::Steer { prompt, turn });
                Ok(())
            }
            Turn::Idle if !self.held && !self.steering() => self.start_turn().await,
            _ => Ok(()),
        }
    }

    fn steering(&self) -> bool {
        self.asked
            .values()
            .any(|asked| matches!(asked, Asked::Steer { .. }))
    }

    async fn start_turn(&mut self) -> Result<()> {
        let prompt = Prompt::merge(std::mem::take(&mut self.queued));
        let mut params = json!({ "threadId": self.thread, "input": input(&prompt) });
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        if let Some(effort) = &self.effort {
            params["effort"] = json!(effort);
        }
        let id = self.rpc.request("turn/start", params).await?;
        self.asked.insert(id, Asked::TurnStart);
        self.turn = Turn::Starting;
        self.owed = false;
        self.steer_refused = false;
        self.streamed.clear();
        if !self.announced {
            self.announced = true;
            self.say(AgentEvent::SessionStarted {
                session_id: self.thread.clone(),
            });
        }
        Ok(())
    }

    async fn interrupt(&mut self, turn: &str) -> Result<()> {
        self.cancelling = false;
        let params = json!({ "threadId": self.thread, "turnId": turn });
        let id = self.rpc.request("turn/interrupt", params).await?;
        self.asked.insert(id, Asked::Other("turn/interrupt"));
        Ok(())
    }

    /// The turn Codex is on has an id: what waited on it goes ahead.
    async fn turn_began(&mut self, turn: &str) -> Result<()> {
        if self.turn == Turn::Active(turn.to_string()) {
            return Ok(());
        }
        self.turn = Turn::Active(turn.to_string());
        if self.cancelling {
            return self.interrupt(turn).await;
        }
        self.advance().await
    }

    fn say(&self, event: AgentEvent) {
        let _ = self.output.send(EngineOutput::Event(event));
    }

    fn end_turn(&self, stop_reason: StopReason, error: Option<String>, next_queued: bool) {
        let _ = self.output.send(EngineOutput::TurnEnded {
            stop_reason,
            error,
            next_queued,
        });
    }

    async fn message(
        &mut self,
        message: Incoming,
        answered: &Answered,
        replied: &Replied,
    ) -> Result<()> {
        match message {
            Incoming::Notification { method, params } => self.notified(&method, &params).await,
            Incoming::Request { id, method, params } => {
                self.requested(id, &method, params, answered, replied).await
            }
            Incoming::Response { id, result } => self.response(id, result).await,
        }
    }

    async fn notified(&mut self, method: &str, params: &Value) -> Result<()> {
        // A subagent's thread reports here too; its work shows as the call that started it.
        let thread = params.get("threadId").and_then(Value::as_str);
        if thread.is_some_and(|thread| thread != self.thread) {
            return Ok(());
        }
        let text = |key: &str| params.get(key).and_then(Value::as_str).unwrap_or_default();
        let server = self.host_server();
        match method {
            "turn/started" => {
                let turn = params.pointer("/turn/id").and_then(Value::as_str);
                if let Some(turn) = turn {
                    self.turn_began(turn).await?;
                }
            }
            "item/started" => {
                let Some(item) = params.get("item") else {
                    return Ok(());
                };
                if let Some(tool) = map::tool_use(item, &server) {
                    let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
                    self.items.insert(id.to_string(), tool);
                }
                if let Some(event) = map::started(item, &server) {
                    self.speaking = None;
                    self.say(event);
                }
            }
            "item/completed" => {
                let Some(item) = params.get("item") else {
                    return Ok(());
                };
                let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
                self.items.remove(id);
                if let Some(event) = map::completed(item, &server) {
                    self.say(event);
                } else if item.get("type").and_then(Value::as_str) == Some("agentMessage")
                    && !self.streamed.contains(id)
                {
                    let said = item.get("text").and_then(Value::as_str).unwrap_or_default();
                    self.chunk(MessageRole::Agent, id, said);
                }
            }
            "item/agentMessage/delta" => {
                self.streamed.insert(text("itemId").to_string());
                self.chunk(MessageRole::Agent, text("itemId"), text("delta"));
            }
            "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                let part = params
                    .get("summaryIndex")
                    .or_else(|| params.get("contentIndex"))
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let speaker = format!("{}#{part}", text("itemId"));
                self.chunk(MessageRole::Thought, &speaker, text("delta"));
            }
            "turn/plan/updated" => self.say(map::plan(params)),
            "thread/tokenUsage/updated" => {
                self.usage = map::usage(params).or(self.usage);
                if let Some((before, total)) = map::spent(params) {
                    let from = self.spent.map_or(before, |(from, _)| from);
                    self.spent = Some((from, total));
                }
            }
            "turn/completed" => {
                let turn = params.get("turn").cloned().unwrap_or(Value::Null);
                self.turn_completed(&turn).await?;
            }
            _ => {}
        }
        Ok(())
    }

    /// A message or thought as it streams. Two in a row would otherwise run together.
    fn chunk(&mut self, role: MessageRole, speaker: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut text = text.to_string();
        if self.speaking.as_deref().is_some_and(|last| last != speaker) {
            text.insert_str(0, "\n\n");
        }
        self.speaking = Some(speaker.to_string());
        self.say(AgentEvent::MessageChunk { role, text });
    }

    async fn turn_completed(&mut self, turn: &Value) -> Result<()> {
        self.turn = Turn::Idle;
        self.cancelling = false;
        self.steer_refused = false;
        self.speaking = None;
        self.items.clear();
        // Codex stopped waiting on them, and the host drops their cards with the turn.
        self.waiting.clear();
        let tokens = self.spent.take().map(|(from, to)| to.since(from));
        if let Some((used_tokens, context_size)) = self.usage.take() {
            let _ = self.output.send(EngineOutput::Usage {
                used_tokens,
                context_size,
                turn_cost_usd: None,
                tokens,
            });
        }
        let (stop_reason, error) = map::turn_end(turn);
        // A prompt Codex hasn't answered for yet either joined this turn or missed it; if it
        // missed, it starts the next, which `steered` settles once Codex says.
        self.owed = !self.held && self.steering();
        let next = !self.held && (self.owed || !self.queued.is_empty());
        self.end_turn(stop_reason, error, next);
        self.advance().await
    }

    async fn response(
        &mut self,
        id: u64,
        result: std::result::Result<Value, String>,
    ) -> Result<()> {
        match (self.asked.remove(&id), result) {
            (Some(Asked::TurnStart), Ok(started)) => {
                let turn = started.pointer("/turn/id").and_then(Value::as_str);
                // `turn/completed` can't have come first: a turn's answer precedes its events.
                if let (Some(turn), Turn::Starting) = (turn, &self.turn) {
                    self.turn_began(turn).await?;
                }
            }
            (Some(Asked::TurnStart), Err(error)) => {
                self.turn = Turn::Idle;
                self.cancelling = false;
                self.end_turn(StopReason::failed(None), Some(error), false);
            }
            (Some(Asked::Steer { .. }), Ok(_)) => self.steered().await?,
            (Some(Asked::Steer { prompt, turn }), Err(error)) => {
                log::info!("codex didn't take a prompt into its turn: {error}");
                self.queued.push(prompt);
                self.steer_refused |= self.turn == Turn::Active(turn);
                self.steered().await?;
            }
            (Some(Asked::Other(method)), Err(error)) => log::warn!("codex {method}: {error}"),
            (Some(Asked::Other(_)), Ok(_)) | (None, _) => {}
        }
        Ok(())
    }

    /// Codex said whether a mid-turn prompt made it into its turn. If the turn ended meanwhile
    /// on the promise of another, this is where that turn starts, or turns out not to be needed.
    async fn steered(&mut self) -> Result<()> {
        if self.steering() {
            return Ok(());
        }
        let owed = std::mem::take(&mut self.owed) && self.turn == Turn::Idle;
        if owed && (self.queued.is_empty() || self.held) {
            let reason = if self.held {
                StopReason::failed(Some("interrupted".into()))
            } else {
                StopReason::EndTurn
            };
            self.end_turn(reason, None, false);
            return Ok(());
        }
        self.advance().await
    }

    fn host_server(&self) -> String {
        self.host
            .as_ref()
            .map(|host| host.server_name.clone())
            .unwrap_or_default()
    }

    async fn requested(
        &mut self,
        id: Value,
        method: &str,
        params: Value,
        answered: &Answered,
        replied: &Replied,
    ) -> Result<()> {
        let text = |key: &str| params.get(key).and_then(Value::as_str);
        let item = text("itemId").map(str::to_string);
        match method {
            "item/commandExecution/requestApproval" | "execCommandApproval" => {
                let command = map::unwrap_shell(text("command").unwrap_or_default());
                let tool = ToolUse {
                    role: ToolRole::Command {
                        command: command.clone(),
                        description: text("reason").map(str::to_string),
                    },
                    title: command,
                    detail: None,
                    locations: Vec::new(),
                };
                self.ask(id, Waiting::Approval, item, &tool, Vec::new(), answered);
            }
            "item/fileChange/requestApproval" | "applyPatchApproval" => {
                let known = item.as_ref().and_then(|item| self.items.get(item)).cloned();
                let tool = known.unwrap_or_else(|| ToolUse {
                    role: ToolRole::Edit {
                        verb: EditVerb::Edited,
                    },
                    title: "Edit".into(),
                    detail: None,
                    locations: text("grantRoot").map(str::to_string).into_iter().collect(),
                });
                self.ask(id, Waiting::Approval, item, &tool, Vec::new(), answered);
            }
            "item/permissions/requestApproval" => {
                let tool = ToolUse {
                    role: ToolRole::Other {
                        name: "Extra access".into(),
                    },
                    title: "Extra access".into(),
                    detail: None,
                    locations: text("reason").map(str::to_string).into_iter().collect(),
                };
                let asked = params.get("permissions").cloned().unwrap_or(json!({}));
                self.ask(
                    id,
                    Waiting::Access { asked },
                    item,
                    &tool,
                    Vec::new(),
                    answered,
                );
            }
            "item/tool/requestUserInput" => {
                let (ids, questions): (Vec<_>, Vec<_>) = map::questions(&params)
                    .into_iter()
                    .map(|(id, question)| ((id, question.question.clone()), question))
                    .unzip();
                let tool = ToolUse {
                    role: ToolRole::Other {
                        name: "Question".into(),
                    },
                    title: "Question".into(),
                    detail: None,
                    locations: Vec::new(),
                };
                self.ask(
                    id,
                    Waiting::Questions(ids),
                    item,
                    &tool,
                    questions,
                    answered,
                );
            }
            "item/tool/call" => {
                let name = text("tool").unwrap_or_default().to_string();
                let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
                let allowed = self
                    .host
                    .as_ref()
                    .is_some_and(|host| host.allowed.contains(&name));
                if allowed {
                    self.call_host(id, name, arguments, replied);
                } else {
                    let tool = map::tool_use(
                        &json!({ "type": "dynamicToolCall", "tool": name }),
                        &self.host_server(),
                    );
                    let call = text("callId").map(str::to_string);
                    let waiting = Waiting::HostTool { name, arguments };
                    if let Some(tool) = tool {
                        self.ask(id, waiting, call, &tool, Vec::new(), answered);
                    }
                }
            }
            "mcpServer/elicitation/request" => {
                let declined = json!({ "action": "decline", "content": null, "_meta": null });
                self.rpc.respond(&id, declined).await?;
            }
            other => {
                self.rpc
                    .refuse(&id, &format!("Cormux doesn't answer {other}"))
                    .await?;
            }
        }
        Ok(())
    }

    /// Puts a request to the host. Its answer comes back to the loop; one that never comes means
    /// the turn ended, and Codex stopped waiting for it.
    fn ask(
        &mut self,
        request: Value,
        waiting: Waiting,
        tool_call_id: Option<String>,
        tool: &ToolUse,
        questions: Vec<crate::model::AgentQuestion>,
        answered: &Answered,
    ) {
        self.next_permission += 1;
        let id = format!("codex-{}", self.next_permission);
        let (respond, answer) = oneshot::channel();
        let asked = self
            .output
            .send(EngineOutput::Permission(PermissionRequest {
                id: id.clone(),
                tool_call_id,
                tool: tool.name(),
                role: tool.role.clone(),
                detail: tool.asks_about(),
                questions,
                respond,
            }));
        if asked.is_err() {
            return;
        }
        self.waiting.insert(id.clone(), (request, waiting));
        let answered = answered.clone();
        tokio::spawn(async move {
            if let Ok(answer) = answer.await {
                let _ = answered.send((id, answer));
            }
        });
    }

    async fn answered(
        &mut self,
        id: &str,
        answer: PermissionAnswer,
        replied: &Replied,
    ) -> Result<()> {
        let Some((request, waiting)) = self.waiting.remove(id) else {
            return Ok(());
        };
        let allowed = !matches!(answer, PermissionAnswer::Deny { .. });
        let result = match waiting {
            Waiting::Approval => {
                json!({ "decision": if allowed { "accept" } else { "decline" } })
            }
            Waiting::Access { asked } => json!({
                "permissions": if allowed { asked } else { json!({}) },
                "scope": "turn",
            }),
            Waiting::Questions(questions) => {
                let given = match answer {
                    PermissionAnswer::Answer { answers } => answers,
                    _ => Default::default(),
                };
                let answers: serde_json::Map<String, Value> = questions
                    .into_iter()
                    .filter_map(|(id, question)| {
                        let answer = given.get(&question)?;
                        Some((id, json!({ "answers": [answer] })))
                    })
                    .collect();
                json!({ "answers": answers })
            }
            Waiting::HostTool { name, arguments } => {
                if allowed {
                    self.call_host(request, name, arguments, replied);
                    return Ok(());
                }
                let PermissionAnswer::Deny { message } = answer else {
                    return Ok(());
                };
                tool_result(&message, false)
            }
        };
        self.rpc.respond(&request, result).await
    }

    /// Runs one of the host's tools and hands Codex what it returned.
    fn call_host(&self, request: Value, name: String, arguments: Value, replied: &Replied) {
        let (host, replied, server) = (self.output.clone(), replied.clone(), self.host_server());
        tokio::spawn(async move {
            let call = json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": name, "arguments": arguments },
            });
            let reply = ask_host(&host, server, call).await;
            let _ = replied.send((request, host_result(&reply)));
        });
    }
}

fn input(prompt: &Prompt) -> Vec<Value> {
    let mut input = vec![json!({ "type": "text", "text": prompt.text, "text_elements": [] })];
    input.extend(prompt.images.iter().map(|image| {
        json!({
            "type": "image",
            "url": format!("data:{};base64,{}", image.media_type, image.data_base64),
        })
    }));
    input
}

fn tool_result(text: &str, success: bool) -> Value {
    json!({ "contentItems": [{ "type": "inputText", "text": text }], "success": success })
}

/// An MCP `tools/call` reply as a dynamic tool's result.
fn host_result(reply: &Value) -> Value {
    if let Some(error) = reply.get("error") {
        let message = error.get("message").and_then(Value::as_str);
        return tool_result(message.unwrap_or("The tool failed"), false);
    }
    let content = reply.pointer("/result/content").and_then(Value::as_array);
    let text = content
        .into_iter()
        .flatten()
        .filter_map(|block| block.get("text").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let failed = reply.pointer("/result/isError").and_then(Value::as_bool) == Some(true);
    tool_result(&text, !failed)
}

#[cfg(test)]
mod tests;
