//! Timers and watches: how a thread's agent waits for something outside the conversation (CI, a
//! deploy, a review, a time) without polling in its turn. It sets one with a host tool and ends
//! its turn; when the time comes or the shell check passes, the thread gets a `<wakeup>` turn.
//!
//! A row is stored until its wakeup is delivered or it's cancelled, so both survive a restart.
//! One task ticks every few seconds: a timer that is due, or a watch whose time is up, goes off
//! (`fired`), a watch that is due runs its check in the thread's worktree, and what went off is
//! delivered to each thread that is idle, all of a thread's at once. A thread that is busy or
//! paused gets them when it's next idle. A thread with something scheduled isn't waiting on the
//! user, so the sidebar shows it as waiting rather than needing you.

mod store;
pub mod watch;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use specta::Type;

use crate::error::{Error, Result};
pub use crate::model::{Fired, ScheduledKind};
use crate::model::{ThreadStatus, WorkspaceLifecycle};
use crate::state::AppState;
use crate::transcript::{TranscriptEvent, Wakeup};

pub(crate) use store::live_in;

const TICK: Duration = Duration::from_secs(5);
/// Timers and watches one thread may have waiting at once.
pub const MAX_PER_THREAD: usize = 5;
const MINUTE_MS: i64 = 60_000;
const MAX_DELAY_MS: i64 = 7 * 24 * 60 * MINUTE_MS;
const WATCH_EVERY_MINUTES: (i64, i64, i64) = (1, 2, 60);
const WATCH_FOR_HOURS: (f64, f64, f64) = (0.1, 4.0, 48.0);
const NOTE_LIMIT: usize = 500;
const COMMAND_LIMIT: usize = 2_000;

/// When a watch's check counts as passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WatchUntil {
    /// The check exits 0.
    ExitZero,
    /// The check prints something other than it did the first time.
    OutputChanges,
}

impl WatchUntil {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExitZero => "exitZero",
            Self::OutputChanges => "outputChanges",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "outputChanges" => Self::OutputChanges,
            _ => Self::ExitZero,
        }
    }

    fn from_tool(raw: Option<&str>) -> Result<Self> {
        match raw.unwrap_or("exit_zero") {
            "exit_zero" => Ok(Self::ExitZero),
            "output_changes" => Ok(Self::OutputChanges),
            other => Err(Error::Mcp(format!(
                "until must be exit_zero or output_changes, not {other}"
            ))),
        }
    }
}

/// A timer or watch a thread is waiting on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledRow {
    pub id: String,
    pub thread_id: String,
    pub kind: ScheduledKind,
    pub note: String,
    /// A timer's time, or a watch's next check.
    pub due_at_ms: i64,
    pub command: Option<String>,
    pub every_secs: Option<i64>,
    pub until: Option<WatchUntil>,
    pub expires_at_ms: Option<i64>,
    pub checks: i64,
    pub last_checked_at_ms: Option<i64>,
    pub last_exit: Option<i64>,
    #[serde(skip)]
    pub baseline_output: Option<String>,
    pub last_output: Option<String>,
    /// Set once it went off; it's delivered when the thread is next idle.
    pub fired: Option<Fired>,
    pub created_at_ms: i64,
}

impl ScheduledRow {
    fn wakeup(&self) -> Wakeup {
        let watch = self.kind == ScheduledKind::Watch;
        Wakeup {
            id: self.id.clone(),
            kind: self.kind,
            fired: self.fired.unwrap_or(Fired::Due),
            note: self.note.clone(),
            command: self.command.clone(),
            exit: self.last_exit,
            output: if watch {
                self.last_output.clone()
            } else {
                None
            },
            checks: self.checks,
        }
    }

    fn for_agent(&self) -> Value {
        json!({
            "id": self.id,
            "kind": self.kind.as_str(),
            "note": self.note,
            "dueAt": crate::time::iso_at_ms(self.due_at_ms),
            "command": self.command,
            "everyMinutes": self.every_secs.map(|secs| secs / 60),
            "until": self.until.map(WatchUntil::as_str),
            "expiresAt": self.expires_at_ms.map(crate::time::iso_at_ms),
            "checks": self.checks,
            "lastExit": self.last_exit,
            "fired": self.fired.map(Fired::as_str),
        })
    }
}

/// The scheduler's own state: which watches are mid-check, and one delivery at a time.
#[derive(Default)]
pub struct Schedule {
    checking: Mutex<HashSet<String>>,
    delivering: tokio::sync::Mutex<()>,
    /// Something was scheduled, so a ticker sleeping with nothing to do should look again.
    wake: tokio::sync::Notify,
    /// Ticks run, for tests to count.
    #[cfg(test)]
    ticks: std::sync::atomic::AtomicUsize,
}

impl Schedule {
    /// Claims `id` for a check; false when one is already running.
    fn begin_check(&self, id: &str) -> bool {
        self.checking
            .lock()
            .map(|mut set| set.insert(id.to_string()))
            .unwrap_or(false)
    }

    fn end_check(&self, id: &str) {
        if let Ok(mut set) = self.checking.lock() {
            set.remove(id);
        }
    }
}

fn check_room(state: &AppState, caller: &str) -> Result<()> {
    let waiting = state.store.scheduled_for_thread(caller)?.len();
    if waiting >= MAX_PER_THREAD {
        return Err(Error::Mcp(format!(
            "this thread already has {waiting} timers and watches; cancel one with cancel_scheduled first"
        )));
    }
    Ok(())
}

fn note(raw: String) -> Result<String> {
    if raw.chars().count() > NOTE_LIMIT {
        return Err(Error::Mcp(format!(
            "note must be at most {NOTE_LIMIT} characters"
        )));
    }
    Ok(raw)
}

/// When a timer set now goes off: `in_minutes` from now, or at an ISO 8601 time with an offset.
fn timer_due(now_ms: i64, in_minutes: Option<f64>, at: Option<&str>) -> Result<i64> {
    let due = match (in_minutes, at) {
        (Some(minutes), None) if minutes.is_finite() => now_ms + (minutes * 60_000.0) as i64,
        (None, Some(at)) => crate::time::parse_iso_ms(at).ok_or_else(|| {
            Error::Mcp(format!(
                "at must be an ISO 8601 time with a Z or an offset, like 2026-05-01T14:30:00+01:00, not {at}"
            ))
        })?,
        _ => {
            return Err(Error::Mcp(
                "give exactly one of in_minutes or at".to_string(),
            ));
        }
    };
    if due < now_ms + MINUTE_MS - 1_000 {
        return Err(Error::Mcp("a wakeup must be at least a minute away".into()));
    }
    if due > now_ms + MAX_DELAY_MS {
        return Err(Error::Mcp("a wakeup can be at most 7 days away".into()));
    }
    Ok(due)
}

pub fn schedule_wakeup(
    state: &AppState,
    caller: &str,
    in_minutes: Option<f64>,
    at: Option<&str>,
    note_text: String,
) -> Result<Value> {
    check_room(state, caller)?;
    let now = crate::time::unix_ms();
    let row = ScheduledRow {
        id: new_id(),
        thread_id: caller.to_string(),
        kind: ScheduledKind::Timer,
        note: note(note_text)?,
        due_at_ms: timer_due(now, in_minutes, at)?,
        command: None,
        every_secs: None,
        until: None,
        expires_at_ms: None,
        checks: 0,
        last_checked_at_ms: None,
        last_exit: None,
        baseline_output: None,
        last_output: None,
        fired: None,
        created_at_ms: now,
    };
    state.store.insert_scheduled(&row)?;
    state.schedule.wake.notify_one();
    state.out.changed();
    Ok(json!({
        "id": row.id,
        "dueAt": crate::time::iso_at_ms(row.due_at_ms),
        "next": "End your turn now. This thread gets a <wakeup> message when it's due.",
    }))
}

pub struct WatchInput {
    pub command: String,
    pub note: String,
    pub every_minutes: Option<i64>,
    pub until: Option<String>,
    pub for_hours: Option<f64>,
}

/// Sets up a watch after running its check once, so a broken command, or one that already
/// passes, is answered now rather than after the agent has ended its turn.
pub async fn watch(state: &AppState, caller: &str, input: WatchInput) -> Result<Value> {
    check_room(state, caller)?;
    let until = WatchUntil::from_tool(input.until.as_deref())?;
    if input.command.chars().count() > COMMAND_LIMIT {
        return Err(Error::Mcp(format!(
            "command must be at most {COMMAND_LIMIT} characters"
        )));
    }
    let (min, default, max) = WATCH_EVERY_MINUTES;
    let every = input.every_minutes.unwrap_or(default);
    if !(min..=max).contains(&every) {
        return Err(Error::Mcp(format!(
            "every_minutes must be from {min} to {max}"
        )));
    }
    let (min, default, max) = WATCH_FOR_HOURS;
    let hours = input.for_hours.unwrap_or(default);
    if !(min..=max).contains(&hours) {
        return Err(Error::Mcp(format!("for_hours must be from {min} to {max}")));
    }
    let note = note(input.note)?;
    let cwd = worktree(state, caller).await?;
    let env = state.shell_env.current().await;
    let first = watch::run(&env, &cwd, &input.command, watch::CHECK_TIMEOUT).await;
    if first.exit == Some(127) {
        return Err(Error::Mcp(format!(
            "the check's command wasn't found, so no watch was set: {}",
            first.output
        )));
    }
    let now = crate::time::unix_ms();
    let mut row = ScheduledRow {
        id: new_id(),
        thread_id: caller.to_string(),
        kind: ScheduledKind::Watch,
        note,
        due_at_ms: now,
        command: Some(input.command),
        every_secs: Some(every * 60),
        until: Some(until),
        expires_at_ms: Some(now + (hours * 3_600_000.0) as i64),
        checks: 0,
        last_checked_at_ms: None,
        last_exit: None,
        baseline_output: None,
        last_output: None,
        fired: None,
        created_at_ms: now,
    };
    apply_check(&mut row, &first, now);
    if row.fired == Some(Fired::Met) {
        return Ok(json!({
            "watching": false,
            "alreadyPassed": true,
            "exit": first.exit,
            "output": first.output,
            "next": "The check passes already, so no watch was set. Carry on with what you were waiting to do.",
        }));
    }
    state.store.insert_scheduled(&row)?;
    state.schedule.wake.notify_one();
    state.out.changed();
    Ok(json!({
        "watching": true,
        "id": row.id,
        "firstCheck": { "exit": first.exit, "output": first.output },
        "everyMinutes": every,
        "expiresAt": row.expires_at_ms.map(crate::time::iso_at_ms),
        "next": "End your turn now. This thread gets a <wakeup> message when the check passes or the watch runs out of time.",
    }))
}

/// Folds one check's result into a watch: it passes, or it waits until the next check. A check
/// that didn't finish says nothing about the condition, and never becomes the baseline.
fn apply_check(row: &mut ScheduledRow, result: &watch::CheckResult, now: i64) {
    row.checks += 1;
    row.last_checked_at_ms = Some(now);
    row.last_exit = result.exit;
    row.last_output = Some(result.output.clone());
    let finished = result.exit.is_some();
    let met = finished
        && match row.until.unwrap_or(WatchUntil::ExitZero) {
            WatchUntil::ExitZero => result.exit == Some(0),
            WatchUntil::OutputChanges => row
                .baseline_output
                .as_ref()
                .is_some_and(|baseline| *baseline != result.output),
        };
    if finished && row.baseline_output.is_none() {
        row.baseline_output = Some(result.output.clone());
    }
    if met {
        row.fired = Some(Fired::Met);
    } else {
        row.due_at_ms = now + row.every_secs.unwrap_or(120) * 1000;
    }
}

pub fn list(state: &AppState, caller: &str) -> Result<Value> {
    let rows = state.store.scheduled_for_thread(caller)?;
    Ok(json!({ "scheduled": rows.iter().map(ScheduledRow::for_agent).collect::<Vec<_>>() }))
}

/// Cancels a timer or watch. From an agent, only one of its own thread's.
pub fn cancel(state: &AppState, caller: Option<&str>, id: &str) -> Result<()> {
    let unknown = || Error::Invalid(format!("no timer or watch {id}"));
    let row = state.store.scheduled_by_id(id)?.ok_or_else(unknown)?;
    if caller.is_some_and(|caller| caller != row.thread_id) {
        return Err(unknown());
    }
    state.store.delete_scheduled(id)?;
    state.out.changed();
    Ok(())
}

async fn worktree(state: &AppState, thread_id: &str) -> Result<PathBuf> {
    let thread = state
        .store
        .thread_by_id(thread_id)?
        .ok_or_else(|| Error::Mcp(format!("unknown thread {thread_id}")))?;
    let workspace = state.workspaces.get(&thread.workspace_id).await?;
    if workspace.worktree_path.is_empty() {
        return Err(Error::Mcp("this thread has no worktree yet".into()));
    }
    Ok(PathBuf::from(workspace.worktree_path))
}

fn new_id() -> String {
    format!("wk-{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

/// Ticks for the life of the app.
pub fn start(state: &AppState) {
    tauri::async_runtime::spawn(run(state.clone()));
}

/// Ticks every few seconds while anything is scheduled. With nothing, it sleeps until
/// something is, rather than opening a write transaction every few seconds for nothing. The
/// ticks stay short while something waits, rather than sleeping until it's due, since a Mac
/// asleep doesn't move the clock a sleep counts by.
async fn run(state: AppState) {
    loop {
        #[cfg(test)]
        state
            .schedule
            .ticks
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if tick(&state).await {
            tokio::select! {
                () = tokio::time::sleep(TICK) => {}
                () = state.schedule.wake.notified() => {}
            }
        } else {
            state.schedule.wake.notified().await;
        }
    }
}

/// Fires what is due, starts the checks that are due, and delivers what went off. Returns
/// whether anything was scheduled.
pub(crate) async fn tick(state: &AppState) -> bool {
    if let Err(error) = state.store.drop_dead_scheduled() {
        log::warn!("dropping torn-down threads' timers: {error}");
    }
    let rows = match state.store.live_scheduled() {
        Ok(rows) => rows,
        Err(error) => {
            log::warn!("reading timers and watches: {error}");
            return true;
        }
    };
    if rows.is_empty() {
        return false;
    }
    let now = crate::time::unix_ms();
    let mut deliver_to = HashSet::new();
    let mut changed = false;
    for row in rows {
        if row.fired.is_some() {
            deliver_to.insert(row.thread_id);
            continue;
        }
        let fired = match row.kind {
            ScheduledKind::Timer if row.due_at_ms <= now => Some(Fired::Due),
            ScheduledKind::Watch if row.expires_at_ms.is_some_and(|at| at <= now) => {
                Some(Fired::Expired)
            }
            _ => None,
        };
        if let Some(fired) = fired {
            match state.store.fire_scheduled(&row.id, fired) {
                Ok(()) => {
                    changed = true;
                    deliver_to.insert(row.thread_id);
                }
                Err(error) => log::warn!("firing {}: {error}", row.id),
            }
        } else if row.kind == ScheduledKind::Watch
            && row.due_at_ms <= now
            && state.schedule.begin_check(&row.id)
        {
            let state = state.clone();
            tauri::async_runtime::spawn(async move {
                let id = row.id.clone();
                check(&state, row).await;
                state.schedule.end_check(&id);
            });
        }
    }
    if changed {
        state.out.changed();
    }
    for thread_id in deliver_to {
        deliver(state, &thread_id).await;
    }
    true
}

async fn check(state: &AppState, mut row: ScheduledRow) {
    let Some(command) = row.command.clone() else {
        return;
    };
    let cwd = match worktree(state, &row.thread_id).await {
        Ok(cwd) => cwd,
        Err(error) => {
            log::warn!("watch {}: {error}", row.id);
            return;
        }
    };
    let env = state.shell_env.current().await;
    let result = watch::run(&env, &cwd, &command, watch::CHECK_TIMEOUT).await;
    apply_check(&mut row, &result, crate::time::unix_ms());
    match state.store.record_check(&row) {
        Ok(true) => {
            state.out.changed();
            if row.fired.is_some() {
                deliver(state, &row.thread_id).await;
            }
        }
        Ok(false) => {}
        Err(error) => log::warn!("recording watch {}: {error}", row.id),
    }
}

/// Hands a thread everything that went off for it, as one turn, once it's idle. A thread that
/// is busy, paused, setting up or being torn down keeps them for a later tick.
pub(crate) async fn deliver(state: &AppState, thread_id: &str) {
    let _one_at_a_time = state.schedule.delivering.lock().await;
    let fired: Vec<ScheduledRow> = match state.store.scheduled_for_thread(thread_id) {
        Ok(rows) => rows.into_iter().filter(|row| row.fired.is_some()).collect(),
        Err(error) => {
            log::warn!("reading {thread_id}'s wakeups: {error}");
            return;
        }
    };
    if fired.is_empty() {
        return;
    }
    let thread = match state.store.thread_by_id(thread_id) {
        Ok(Some(thread)) if !thread.retired && thread.status == ThreadStatus::Idle => thread,
        Ok(_) => return,
        Err(error) => {
            log::warn!("reading thread {thread_id} to wake: {error}");
            return;
        }
    };
    let settled = state
        .workspaces
        .get(&thread.workspace_id)
        .await
        .is_ok_and(|workspace| {
            !matches!(
                workspace.status,
                WorkspaceLifecycle::Provisioning
                    | WorkspaceLifecycle::ProvisioningFailed
                    | WorkspaceLifecycle::TearingDown
            )
        });
    if !settled {
        return;
    }
    let wakeups: Vec<Wakeup> = fired.iter().map(ScheduledRow::wakeup).collect();
    let prompt = Wakeup::prompt(&wakeups);
    match crate::turn::start_as(state, &thread, TranscriptEvent::wakeups(wakeups), prompt).await {
        Ok(_) => {
            for row in &fired {
                if let Err(error) = state.store.delete_scheduled(&row.id) {
                    log::warn!("clearing delivered wakeup {}: {error}", row.id);
                }
            }
            state.out.changed();
        }
        Err(error) => log::warn!("waking thread {thread_id}: {error}"),
    }
}

/// Which live workspaces' own threads have something scheduled: they're waiting on that, not
/// on the user.
pub fn waiting_workspaces(
    scheduled: &[ScheduledRow],
    own: &[crate::snapshot::WorkspaceOwnThread],
) -> HashMap<String, usize> {
    let mut waiting = HashMap::new();
    for row in scheduled {
        if let Some(own) = own.iter().find(|own| own.thread_id == row.thread_id) {
            *waiting.entry(own.workspace_id.clone()).or_insert(0) += 1;
        }
    }
    waiting
}

pub mod commands {
    use tauri::State;

    use crate::error::Result;
    use crate::state::AppState;

    /// Cancels a timer or watch from the window.
    #[tauri::command]
    #[specta::specta]
    pub async fn cancel_scheduled(id: String, state: State<'_, AppState>) -> Result<()> {
        super::cancel(&state, None, &id)
    }
}

#[cfg(test)]
mod tests;
