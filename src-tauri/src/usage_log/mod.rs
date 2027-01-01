//! A local log of how Cormux is used, kept for the user to export: turns with their engine, model,
//! effort, tokens, timing and the kinds of tools they called; threads created and deleted;
//! approvals and how long they waited; the app starting and quitting.
//!
//! What it never holds: prompt or reply text, file paths, commands, URLs, search queries or any
//! other tool argument. Each event is a [`UsageEvent`] variant, whose fields are counts, times
//! and short names, so nothing free-form gets in by accident.
//!
//! The database is this Mac's, so rows carry no device: an export stamps every line with this
//! install's id and the Mac's name, and exports from several Macs join with `cat`.

pub mod commands;
pub mod dashboard;
pub mod session;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use rusqlite::OptionalExtension;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::engines::{ToolRole, TurnTokens};
use crate::error::{Error, Result};
use crate::model::StopReason;
use crate::store::Store;

/// This install's id, made on first use and kept in settings.
const DEVICE_ID_KEY: &str = "usageLog.deviceId";

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UsageEvent {
    AppStarted {
        version: String,
        os: String,
        arch: String,
    },
    AppQuit {
        uptime_ms: u64,
        /// How much of that the window had focus.
        focused_ms: u64,
    },
    ThreadCreated {
        thread_id: String,
        workspace_id: String,
        repo: Option<String>,
        /// `lead` or `review`.
        workspace_kind: String,
        engine: String,
        model: Option<String>,
        effort: Option<String>,
        started_by: StartedVia,
    },
    /// A workspace and its threads, deleted.
    WorkspaceDeleted {
        workspace_id: String,
        repo: Option<String>,
        workspace_kind: String,
        thread_ids: Vec<String>,
        /// How long since the workspace was created.
        age_ms: Option<u64>,
        branch_deleted: bool,
    },
    TurnEnded(Box<TurnRecord>),
    ApprovalRequested {
        thread_id: String,
        /// The kind of thing it would do, as the approval card names it.
        tool: String,
        /// The agent asked the user a question rather than for a tool.
        question: bool,
        /// Let through without asking, because Run everything is on.
        auto_approved: bool,
    },
    ApprovalAnswered {
        thread_id: String,
        tool: String,
        decision: ApprovalOutcome,
        /// From the card appearing to the user answering it.
        wait_ms: Option<u64>,
    },
    /// Approvals nobody answered before the engine stopped waiting.
    ApprovalsCancelled {
        thread_id: String,
        count: u32,
    },
    /// A pull request Cormux opened, which it always opens as a draft.
    PullRequestCreated {
        workspace_id: String,
        repo: Option<String>,
        /// Based on another branch of a stack rather than the workspace's base.
        stacked: bool,
        files_changed: u32,
        lines_added: u32,
        lines_deleted: u32,
    },
}

impl UsageEvent {
    fn thread_id(&self) -> Option<&str> {
        match self {
            Self::ThreadCreated { thread_id, .. }
            | Self::ApprovalRequested { thread_id, .. }
            | Self::ApprovalAnswered { thread_id, .. }
            | Self::ApprovalsCancelled { thread_id, .. } => Some(thread_id),
            Self::TurnEnded(turn) => Some(&turn.thread_id),
            Self::AppStarted { .. }
            | Self::AppQuit { .. }
            | Self::WorkspaceDeleted { .. }
            | Self::PullRequestCreated { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartedVia {
    /// From the app: the new thread page, the command palette, a review.
    User,
    /// An agent's `create_thread`, as a thread of its own.
    Thread,
    /// An agent's `create_thread`, as a sub-thread reporting back to it.
    SubThread,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalOutcome {
    Approved,
    Denied,
    Answered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Completed,
    Failed,
    /// Paused, stopped, or its engine shut down on purpose mid-turn.
    Interrupted,
    /// The engine exited by itself mid-turn.
    EngineExited,
}

/// One turn, from its first prompt or report to its end.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TurnRecord {
    pub thread_id: String,
    pub workspace_id: Option<String>,
    pub repo: Option<String>,
    /// `lead` or `reviewer`; none for a scratch's thread.
    pub thread_role: Option<String>,
    pub engine: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub outcome: TurnOutcome,
    /// The engine's reason, for a turn that didn't complete.
    pub stop_reason: Option<String>,
    pub duration_ms: u64,
    /// From the turn starting to the agent's first words.
    pub first_output_ms: Option<u64>,
    pub tokens: Option<TurnTokens>,
    /// What the context held when the turn ended, and the window it fits in.
    pub context_tokens: Option<u64>,
    pub context_window: Option<u64>,
    /// What the turn cost, for an engine that says (Claude).
    pub cost_usd: Option<f64>,
    /// Tool calls by kind (`read`, `edit`, `command`, `mcp`, ...).
    pub tool_calls: BTreeMap<String, u32>,
    pub skills: BTreeMap<String, u32>,
    pub mcp_servers: BTreeMap<String, u32>,
    /// Permission requests and questions, asked of the user or let through.
    pub permission_requests: u32,
    /// The engine already had the next prompt waiting.
    pub queued_next: bool,
}

/// What a turn did as it went, before it's known how it ended. Kept by the engine's pump.
#[derive(Debug, Clone, Default)]
pub struct TurnTally {
    pub started_ms: Option<i64>,
    pub first_output_ms: Option<i64>,
    pub tool_ids: std::collections::HashSet<String>,
    pub tool_calls: BTreeMap<String, u32>,
    pub skills: BTreeMap<String, u32>,
    pub mcp_servers: BTreeMap<String, u32>,
    pub permission_requests: u32,
    pub tokens: Option<TurnTokens>,
    pub context_tokens: Option<u64>,
    pub context_window: Option<u64>,
    pub cost_usd: Option<f64>,
}

impl TurnTally {
    pub fn start(&mut self, now_ms: i64) {
        self.started_ms.get_or_insert(now_ms);
    }

    /// The agent said something.
    pub fn spoke(&mut self, now_ms: i64) {
        self.start(now_ms);
        self.first_output_ms.get_or_insert(now_ms);
    }

    /// A tool call, counted once however many updates it gets.
    pub fn tool(&mut self, id: &str, role: &ToolRole, now_ms: i64) {
        self.start(now_ms);
        if !id.is_empty() && !self.tool_ids.insert(id.to_string()) {
            return;
        }
        *self
            .tool_calls
            .entry(tool_kind(role).to_string())
            .or_default() += 1;
        match role {
            ToolRole::Skill { name } if !name.is_empty() => {
                *self.skills.entry(name.clone()).or_default() += 1;
            }
            ToolRole::Mcp { server, .. } if !server.is_empty() => {
                *self.mcp_servers.entry(server.clone()).or_default() += 1;
            }
            _ => {}
        }
    }

    pub fn usage(
        &mut self,
        used_tokens: u64,
        context_size: u64,
        cost_usd: Option<f64>,
        tokens: Option<TurnTokens>,
    ) {
        self.context_tokens = Some(used_tokens);
        self.context_window = (context_size > 0).then_some(context_size);
        if let Some(cost) = cost_usd {
            *self.cost_usd.get_or_insert(0.0) += cost;
        }
        if let Some(tokens) = tokens {
            self.tokens.get_or_insert_default().add(tokens);
        }
    }
}

/// A tool call's kind, without what it was called on.
fn tool_kind(role: &ToolRole) -> &'static str {
    match role {
        ToolRole::Read => "read",
        ToolRole::Search => "search",
        ToolRole::Edit { .. } => "edit",
        ToolRole::Command { .. } => "command",
        ToolRole::Fetch { .. } => "fetch",
        ToolRole::WebSearch { .. } => "web_search",
        ToolRole::Skill { .. } => "skill",
        ToolRole::Mcp { .. } => "mcp",
        ToolRole::Subagent { .. } => "subagent",
        ToolRole::ToolLookup => "tool_lookup",
        ToolRole::PlanMode => "plan_mode",
        ToolRole::Other { .. } => "other",
    }
}

/// How a turn ended, as the usage log reads it.
pub fn turn_outcome(stop_reason: Option<&StopReason>, interrupted: bool) -> TurnOutcome {
    match (interrupted, stop_reason) {
        (true, _) => TurnOutcome::Interrupted,
        (false, Some(StopReason::EndTurn)) => TurnOutcome::Completed,
        (false, Some(StopReason::Failed(_))) => TurnOutcome::Failed,
        (false, None) => TurnOutcome::EngineExited,
    }
}

/// Finishes a turn's tally into its record, filling in what the thread runs on. `None` for a
/// turn that never started.
pub fn turn_record(
    store: &Store,
    thread_id: &str,
    tally: TurnTally,
    end: TurnEnding,
    now_ms: i64,
) -> Option<TurnRecord> {
    let started = tally.started_ms?;
    let thread = store.thread_by_id(thread_id).ok().flatten();
    let workspace = thread
        .as_ref()
        .and_then(|thread| store.workspace_by_id(&thread.workspace_id).ok().flatten());
    let repo = workspace
        .as_ref()
        .and_then(|workspace| store.repo(&workspace.repo_id).ok())
        .map(|repo| repo.name);
    let outcome = turn_outcome(end.stop_reason.as_ref(), end.interrupted);
    Some(TurnRecord {
        thread_id: thread_id.to_string(),
        workspace_id: thread.as_ref().map(|thread| thread.workspace_id.clone()),
        repo,
        thread_role: thread
            .as_ref()
            .and_then(|thread| thread.role)
            .map(|role| role.as_str().to_string()),
        engine: thread
            .as_ref()
            .map_or_else(|| "unknown".into(), |thread| thread.engine.clone()),
        model: store.thread_model(thread_id).ok().flatten(),
        effort: store.thread_effort(thread_id).ok().flatten(),
        stop_reason: match &end.stop_reason {
            Some(StopReason::Failed(reason)) => Some(reason.clone()),
            _ => None,
        },
        outcome,
        duration_ms: (now_ms - started).max(0) as u64,
        first_output_ms: tally
            .first_output_ms
            .map(|first| (first - started).max(0) as u64),
        tokens: tally.tokens,
        context_tokens: tally.context_tokens,
        context_window: tally.context_window,
        cost_usd: tally.cost_usd,
        tool_calls: tally.tool_calls,
        skills: tally.skills,
        mcp_servers: tally.mcp_servers,
        permission_requests: tally.permission_requests,
        queued_next: end.queued,
    })
}

/// How the pump saw a turn end.
#[derive(Debug, Clone, Default)]
pub struct TurnEnding {
    /// `None` when the engine went away without ending it.
    pub stop_reason: Option<StopReason>,
    pub interrupted: bool,
    pub queued: bool,
}

/// How a new thread came to be, from who asked for it.
pub fn started_via(started_by: Option<&crate::store::types::StartedBy>) -> StartedVia {
    match started_by {
        None => StartedVia::User,
        Some(by) if by.sub_thread => StartedVia::SubThread,
        Some(_) => StartedVia::Thread,
    }
}

/// Saves `event`. A log that can't be written never stops what it was logging.
pub fn record(store: &Store, event: UsageEvent) {
    if let Err(error) = store.insert_usage_event(&event, crate::time::unix_ms()) {
        log::warn!("saving a usage event: {error}");
    }
}

/// What Settings shows about the log.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UsageSummary {
    pub events: u32,
    pub turns: u32,
    pub threads: u32,
    /// When the oldest event was recorded, in Unix milliseconds.
    pub since_ms: Option<f64>,
    pub device_id: String,
}

impl Store {
    pub fn insert_usage_event(&self, event: &UsageEvent, at_ms: i64) -> Result<()> {
        let Value::Object(mut data) =
            serde_json::to_value(event).map_err(|error| Error::Store(error.to_string()))?
        else {
            return Ok(());
        };
        let kind = match data.remove("type") {
            Some(Value::String(kind)) => kind,
            _ => return Ok(()),
        };
        let id = uuid::Uuid::now_v7().to_string();
        let thread_id = event.thread_id().map(str::to_string);
        let data = Value::Object(data).to_string();
        self.with_conn(|conn| {
            conn.prepare_cached(
                "INSERT INTO usage_events (id, at_ms, kind, thread_id, data)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(rusqlite::params![id, at_ms, kind, thread_id, data])?;
            Ok(())
        })
    }

    /// Every event, oldest first, as its kind and fields.
    #[cfg(test)]
    pub fn usage_events(&self) -> Result<Vec<(String, Value)>> {
        self.with_read(|conn| {
            let mut stmt =
                conn.prepare("SELECT kind, data FROM usage_events ORDER BY at_ms, id")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut events = Vec::new();
            for row in rows {
                let (kind, data) = row?;
                events.push((kind, serde_json::from_str(&data).unwrap_or(Value::Null)));
            }
            Ok(events)
        })
    }

    /// This install's id for the usage log, made the first time it's asked for.
    pub fn usage_device_id(&self) -> Result<String> {
        if let Some(id) = self.get_setting(DEVICE_ID_KEY)? {
            return Ok(id);
        }
        let id = uuid::Uuid::new_v4().to_string();
        self.with_conn(|conn| {
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
                rusqlite::params![DEVICE_ID_KEY, id],
            )?;
            Ok(())
        })?;
        Ok(self.get_setting(DEVICE_ID_KEY)?.unwrap_or(id))
    }

    pub fn usage_summary(&self) -> Result<UsageSummary> {
        let device_id = self.usage_device_id()?;
        self.with_read(|conn| {
            let (events, since_ms, turns, threads) = conn
                .prepare_cached(
                    "SELECT COUNT(*), MIN(at_ms),
                        COUNT(*) FILTER (WHERE kind = 'turn_ended'),
                        COUNT(*) FILTER (WHERE kind = 'thread_created')
                     FROM usage_events",
                )?
                .query_row([], |row| {
                    Ok((
                        row.get::<_, u32>(0)?,
                        row.get::<_, Option<i64>>(1)?,
                        row.get::<_, u32>(2)?,
                        row.get::<_, u32>(3)?,
                    ))
                })
                .optional()?
                .unwrap_or((0, None, 0, 0));
            Ok(UsageSummary {
                events,
                turns,
                threads,
                since_ms: since_ms.map(|ms| ms as f64),
                device_id,
            })
        })
    }

    /// Writes every event recorded at or after `since_ms` to `out`, one JSON object a line,
    /// oldest first. Returns how many it wrote.
    pub fn export_usage(&self, out: &mut impl Write, since_ms: Option<i64>) -> Result<u64> {
        let device = Device {
            id: self.usage_device_id()?,
            name: device_name(),
        };
        self.with_read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, at_ms, kind, data FROM usage_events
                 WHERE at_ms >= ?1 ORDER BY at_ms, id",
            )?;
            let mut rows = stmt.query([since_ms.unwrap_or(i64::MIN)])?;
            let mut written = 0;
            while let Some(row) = rows.next()? {
                let line = export_line(
                    &device,
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    &row.get::<_, String>(3)?,
                );
                serde_json::to_writer(&mut *out, &line)
                    .map_err(|error| Error::Store(error.to_string()))?;
                out.write_all(b"\n")?;
                written += 1;
            }
            out.flush()?;
            Ok(written)
        })
    }
}

struct Device {
    id: String,
    name: Option<String>,
}

/// One exported event: where and when it happened first, then its own fields.
fn export_line(device: &Device, id: String, at_ms: i64, kind: String, data: &str) -> Value {
    let mut line = Map::new();
    line.insert("id".into(), id.into());
    line.insert("at".into(), crate::time::iso_at_ms(at_ms).into());
    line.insert("at_ms".into(), at_ms.into());
    line.insert("type".into(), kind.into());
    line.insert("device_id".into(), device.id.clone().into());
    line.insert(
        "device_name".into(),
        device.name.clone().map_or(Value::Null, Value::String),
    );
    line.insert("app_version".into(), env!("CARGO_PKG_VERSION").into());
    if let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(data) {
        for (key, value) in fields {
            line.entry(key).or_insert(value);
        }
    }
    Value::Object(line)
}

/// The Mac's host name, to tell exports from several Macs apart.
fn device_name() -> Option<String> {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is valid for its whole length, which is what's passed.
    let status = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if status != 0 {
        return None;
    }
    let end = buffer.iter().position(|&byte| byte == 0)?;
    let name = String::from_utf8_lossy(&buffer[..end]).trim().to_string();
    let name = name.strip_suffix(".local").unwrap_or(&name).to_string();
    (!name.is_empty()).then_some(name)
}

/// Writes the export to `path`, replacing what's there.
pub fn export_to(store: &Store, path: &Path, since_ms: Option<i64>) -> Result<u64> {
    let file = std::fs::File::create(path)?;
    let mut out = std::io::BufWriter::new(file);
    store.export_usage(&mut out, since_ms)
}

#[cfg(test)]
mod tests;
