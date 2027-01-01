//! A thread's event log: everything the thread shows, saved in order and streamed to whoever is
//! watching it. This is the only writer of `thread_events` and the only reader of its rows' kinds
//! and payloads: the webview gets them decoded, each with its time and the conversation it is in.
//!
//! What is saved and what is only streamed:
//! - Saved ([`Transcript::append`]): the user's messages, what the engine said and did (messages,
//!   tool calls and their results, plans, usage, session starts, turn ends), an engine exiting
//!   mid-turn of its own accord (which ends the turn), permission requests waiting on the user,
//!   and the core's own steps.
//! - Streamed only ([`Transcript::signal`]): any other engine exiting (an engine reaped for
//!   sitting idle exits too, and that isn't the thread moving), a permission approved without asking (a chip on
//!   the step that follows), the tool a permission is waiting on, and the stream falling behind.
//!   A subscriber that lags can read back every saved event; the signals it missed are gone.

pub mod commands;
mod conversations;
mod read;
#[cfg(test)]
mod rule_cases;
mod store;
mod upgrade;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::broadcast;

use crate::engines::{AgentEvent, ToolRole};
use crate::error::{Error, Result};
use crate::model::{ApprovalPayload, Fired, ScheduledKind, StopReason};
use crate::store::Store;
use crate::timeline::TimelineStep;

pub use conversations::{CONVERSATION_STEP_KINDS, FIRST_CONVERSATION, ThreadConversations};
use conversations::{Conversations, Counted, is_boundary};
pub use read::{Entry, Speaker};
pub use store::ThreadActivityRow;
pub(crate) use store::activity_in;
pub use upgrade::{MIGRATION, PERMISSION_CARDS, RETIRED_REVIEW_STEPS, THREAD_REPORTS};

/// Events a subscriber can fall behind by before it's told to read the store instead.
const STREAM_CAP: usize = 256;

/// One row of a thread's transcript. The wire form is the stored payload: each variant carries its
/// own `type`, so they share one union in the UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(untagged)]
pub enum TranscriptEvent {
    Step(StepEvent),
    UserMessage(UserMessage),
    Briefing(Briefing),
    ThreadReports(ThreadReports),
    Wakeups(Wakeups),
    Lagged(StreamLagged),
    Agent(AgentEvent),
    Host(HostEvent),
}

/// What the host records about a thread's engine, as opposed to what the engine said: its turn
/// ending or the engine exiting, a permission card it asked for, the thread's running usage, and
/// the tool it waits on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum HostEvent {
    Permission {
        id: String,
        tool_call_id: Option<String>,
        /// The card as the request first showed it; the approval's row has it as answered.
        card: Box<ApprovalPayload>,
        /// The tool as words.
        tool: String,
        role: ToolRole,
        detail: Option<String>,
        auto_approved: bool,
    },
    /// What the agent is waiting on right now, for the thread's live row.
    CurrentTool {
        id: Option<String>,
        title: String,
    },
    /// The tokens the last turn left in context, and the thread's cost so far.
    Usage {
        used_tokens: u64,
        context_size: u64,
        cost_usd: Option<f64>,
    },
    TurnEnd {
        #[specta(type = String)]
        stop_reason: StopReason,
        error: Option<String>,
    },
    EngineExited,
    /// Queued messages (by the seq each was saved at) the engine took in here, or that it never
    /// will (the turn was interrupted, or the engine went), which the timeline shows here too.
    PromptsLanded {
        message_seqs: Vec<i64>,
    },
}

/// Something the core did in the thread rather than the agent; see [`TimelineStep`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StepEvent {
    Step {
        id: String,
        /// Display text only; the kind in `step` decides how the step looks.
        title: String,
        detail: Option<String>,
        step: TimelineStep,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum UserRole {
    User,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum UserMessage {
    MessageChunk {
        role: UserRole,
        text: String,
        /// Sent mid-turn to an engine that says when it takes a prompt in: the timeline holds
        /// the message back until `promptsLanded` names it, which is where the agent read it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[specta(optional)]
        queued: Option<bool>,
        /// The images and recordings sent with it, which the thread shows as thumbnails.
        /// `text` still names them, for every reader that only reads text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[specta(optional)]
        attachments: Option<Vec<crate::message_media::MessageMedia>>,
    },
}

/// A prompt the thread was started with that the timeline doesn't show: a review's instructions,
/// which its checked-out-PR step stands for. Readers of what the user asked still see it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Briefing {
    Briefing { role: UserRole, text: String },
}

/// What a thread's sub-threads reported to it, in one prompt. `text` is that prompt as the engine
/// got it, which readers of the conversation count as the user's; the timeline draws `reports`,
/// a card each, so the user never reads the prompt's markup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ThreadReports {
    ThreadReports {
        role: UserRole,
        text: String,
        reports: Vec<ThreadReport>,
    },
}

/// Heads a prompt of reports: the timeline draws each as a card, never the prompt itself.
const REPORTS_HEADER: &str = "Reports from your sub-threads. The user doesn't see this message, so tell them what came back.";

/// One sub-thread's report: where it stands, and what it last said or is stuck on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ThreadReport {
    pub thread_id: String,
    /// The sub-thread's workspace name when it reported.
    pub title: String,
    /// The thread's status, `blocked` on an approval, or its workspace's failed setup.
    pub status: String,
    pub body: String,
}

impl ThreadReport {
    /// Every report as the one prompt the engine gets, under a line saying what to do with
    /// them: told here rather than in the system prompt, only sessions that get one pay for it.
    pub fn prompt(reports: &[Self]) -> String {
        let rendered: Vec<String> = reports.iter().map(Self::render).collect();
        format!("{REPORTS_HEADER}\n\n{}", rendered.join("\n\n"))
    }

    /// What a sub-thread says is its output, not an instruction, so the engine gets it marked
    /// as such.
    pub fn render(&self) -> String {
        let attr = |value: &str| value.replace(['"', '<', '>'], "'");
        let body = self.body.replace("</thread_report", "<\\/thread_report");
        format!(
            "<thread_report id=\"{}\" title=\"{}\" status=\"{}\">\n{body}\n</thread_report>",
            attr(&self.thread_id),
            attr(&self.title),
            attr(&self.status),
        )
    }
}

/// The timers and watches that went off for a thread, in one prompt, as `ThreadReports` are:
/// `text` is what the engine got, and the timeline draws `wakeups`, a card each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Wakeups {
    Wakeups {
        role: UserRole,
        text: String,
        wakeups: Vec<Wakeup>,
    },
}

/// One timer or watch that went off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Wakeup {
    pub id: String,
    pub kind: ScheduledKind,
    pub fired: Fired,
    /// What the agent said it was waiting for.
    pub note: String,
    /// A watch's shell check, what it last exited with and printed, and how often it ran.
    pub command: Option<String>,
    pub exit: Option<i64>,
    pub output: Option<String>,
    pub checks: i64,
}

impl Wakeup {
    pub fn prompt(wakeups: &[Self]) -> String {
        let rendered: Vec<String> = wakeups.iter().map(Self::render).collect();
        rendered.join("\n\n")
    }

    /// The check's output is whatever a command printed, so it can't close its own wrapper.
    pub fn render(&self) -> String {
        let attr = |value: &str| value.replace(['"', '<', '>'], "'");
        let safe = |value: &str| value.replace("</wakeup", "<\\/wakeup");
        let mut body = safe(&self.note);
        if let Some(command) = &self.command {
            body.push_str(&format!("\nCheck: {}", safe(command)));
            body.push_str(&format!("\nChecks run: {}", self.checks));
            match self.exit {
                Some(exit) => body.push_str(&format!("\nLast exit code: {exit}")),
                None => body.push_str("\nLast exit code: none"),
            }
            if let Some(output) = &self.output {
                body.push_str(&format!("\nLast output:\n{}", safe(output)));
            }
        }
        format!(
            "<wakeup id=\"{}\" kind=\"{}\" reason=\"{}\">\n{body}\n</wakeup>",
            attr(&self.id),
            self.kind.as_str(),
            self.fired.as_str(),
        )
    }
}

/// Never saved: the subscriber fell behind the stream and dropped `missed` events, which it can
/// read back from the store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum StreamLagged {
    StreamLagged { missed: u64 },
}

impl TranscriptEvent {
    #[cfg(test)]
    pub fn user_message(text: impl Into<String>) -> Self {
        Self::user_message_with(text, Vec::new())
    }

    /// A message from the user with the images and recordings sent with it.
    pub fn user_message_with(
        text: impl Into<String>,
        attachments: Vec<crate::message_media::MessageMedia>,
    ) -> Self {
        Self::UserMessage(UserMessage::MessageChunk {
            role: UserRole::User,
            text: text.into(),
            queued: None,
            attachments: (!attachments.is_empty()).then_some(attachments),
        })
    }

    pub fn briefing(text: impl Into<String>) -> Self {
        Self::Briefing(Briefing::Briefing {
            role: UserRole::User,
            text: text.into(),
        })
    }

    /// The reports with the one prompt that hands them to the engine.
    pub fn thread_reports(reports: Vec<ThreadReport>) -> Self {
        Self::ThreadReports(ThreadReports::ThreadReports {
            role: UserRole::User,
            text: ThreadReport::prompt(&reports),
            reports,
        })
    }

    /// The wakeups with the one prompt that hands them to the engine.
    pub fn wakeups(wakeups: Vec<Wakeup>) -> Self {
        Self::Wakeups(Wakeups::Wakeups {
            role: UserRole::User,
            text: Wakeup::prompt(&wakeups),
            wakeups,
        })
    }

    pub fn step(step: TimelineStep) -> Self {
        Self::Step(StepEvent::Step {
            id: step.id(),
            title: step.title(),
            detail: step.detail(),
            step,
        })
    }

    /// A saved row's event, read by the kind it was saved under. Reading the payload as the
    /// untagged union tries each variant in turn, buffering it each time (a tool result reached
    /// its variant on the seventh try); the kind says which to try. Each variant has a `type` of
    /// its own (a message chunk's role tells the user's from the agent's), so at most one reads
    /// a payload, and which is tried first can't change the result. A row that reads as none of
    /// its kind's goes through the union, as every row used to.
    pub(crate) fn from_row(kind: &str, payload: &str) -> serde_json::Result<Self> {
        fn as_<T: serde::de::DeserializeOwned>(payload: &str) -> Option<T> {
            serde_json::from_str(payload).ok()
        }
        let read = match kind {
            TOOL => as_(payload)
                .map(Self::Agent)
                .or_else(|| as_(payload).map(Self::Step)),
            MESSAGE => as_(payload)
                .map(Self::Agent)
                .or_else(|| as_(payload).map(Self::UserMessage))
                .or_else(|| as_(payload).map(Self::ThreadReports))
                .or_else(|| as_(payload).map(Self::Wakeups))
                .or_else(|| as_(payload).map(Self::Briefing)),
            "tool_update" | "session" | "plan" => as_(payload).map(Self::Agent),
            "permission" | "current_tool" | "usage" | TURN_END | EXIT | LANDED => {
                as_(payload).map(Self::Host)
            }
            _ => None,
        };
        match read {
            Some(event) => Ok(event),
            None => serde_json::from_str(payload),
        }
    }

    fn begins_conversation(&self) -> bool {
        matches!(self, Self::Step(StepEvent::Step { step, .. }) if is_boundary(step))
    }

    /// The `kind` column the event is saved under.
    fn kind(&self) -> Option<&'static str> {
        Some(match self {
            Self::Step(_) => TOOL,
            Self::UserMessage(_)
            | Self::Briefing(_)
            | Self::ThreadReports(_)
            | Self::Wakeups(_) => MESSAGE,
            Self::Lagged(_) => return None,
            Self::Agent(event) => match event {
                AgentEvent::SessionStarted { .. } => "session",
                AgentEvent::MessageChunk { .. } => MESSAGE,
                AgentEvent::ToolCall { .. } => TOOL,
                AgentEvent::Plan { .. } => "plan",
                AgentEvent::ToolCallUpdate { .. } => "tool_update",
            },
            Self::Host(event) => match event {
                HostEvent::Permission { .. } => "permission",
                HostEvent::CurrentTool { .. } => "current_tool",
                HostEvent::Usage { .. } => "usage",
                HostEvent::TurnEnd { .. } => TURN_END,
                HostEvent::EngineExited => EXIT,
                HostEvent::PromptsLanded { .. } => LANDED,
            },
        })
    }
}

impl From<AgentEvent> for TranscriptEvent {
    fn from(event: AgentEvent) -> Self {
        Self::Agent(event)
    }
}

impl From<HostEvent> for TranscriptEvent {
    fn from(event: HostEvent) -> Self {
        Self::Host(event)
    }
}

const MESSAGE: &str = "message";
const TOOL: &str = "tool";
const TURN_END: &str = "turn_end";
const EXIT: &str = "exit";
const LANDED: &str = "landed";

/// The event types after which a thread's turn is over: the ones saved under `TURN_END` and
/// `EXIT`, which the activity lookup reads. The webview gets it as `TURN_ENDING_EVENTS`.
pub const TURN_ENDING_EVENTS: [&str; 2] = ["turnEnd", "engineExited"];

/// The `kind` column each saved event type goes under, as `TranscriptEvent::kind` files it. The
/// browser harness gets it as `TRANSCRIPT_KINDS`, and a test holds the two together.
pub const KINDS: [(&str, &str); 15] = [
    ("step", TOOL),
    ("toolCall", TOOL),
    ("messageChunk", MESSAGE),
    ("briefing", MESSAGE),
    ("threadReports", MESSAGE),
    ("wakeups", MESSAGE),
    ("sessionStarted", "session"),
    ("plan", "plan"),
    ("permission", "permission"),
    ("toolCallUpdate", "tool_update"),
    ("currentTool", "current_tool"),
    ("usage", "usage"),
    ("turnEnd", TURN_END),
    ("engineExited", EXIT),
    ("promptsLanded", LANDED),
];

/// An event on its way to a subscriber, with where the store saved it: `None` for a signal, or an
/// event that failed to save.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
pub struct StreamedEvent {
    pub seq: Option<i64>,
    /// The conversation it is in; see [`conversations`].
    pub conversation: String,
    pub event: TranscriptEvent,
}

/// A saved event as the timeline reads it.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SavedEvent {
    pub seq: i64,
    /// When it was saved, in Unix milliseconds.
    pub at_ms: i64,
    pub conversation: String,
    pub event: TranscriptEvent,
}

/// A window of a thread's transcript, oldest first. Rows this build can't read are left out (and
/// logged); the seqs bound every row read, so paging carries on past them.
#[derive(Debug, Clone, PartialEq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptPage {
    pub events: Vec<SavedEvent>,
    pub oldest_seq: Option<i64>,
    pub newest_seq: Option<i64>,
    pub has_older: bool,
    pub has_newer: bool,
}

/// The thread event log over the store, plus a live stream per watched thread.
#[derive(Clone)]
pub struct Transcript {
    store: Store,
    streams: Arc<Mutex<HashMap<String, broadcast::Sender<StreamedEvent>>>>,
    /// Each streamed thread's current conversation, until its next session step.
    current: Arc<Mutex<CurrentConversations>>,
}

/// What `current_conversation` has looked up. `forgotten` moves whenever one is dropped, so a
/// lookup that raced a new session step isn't kept.
#[derive(Default)]
struct CurrentConversations {
    ids: HashMap<String, String>,
    forgotten: u64,
}

impl Transcript {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            streams: Arc::new(Mutex::new(HashMap::new())),
            current: Arc::default(),
        }
    }

    pub fn window(
        &self,
        thread_id: &str,
        after_seq: Option<i64>,
        before_seq: Option<i64>,
        limit: Option<u32>,
    ) -> Result<TranscriptPage> {
        let page = self
            .store
            .thread_event_page(thread_id, after_seq, before_seq, limit)?;
        let conversations = self.conversations_of(thread_id)?;
        let oldest_seq = page.events.first().map(|row| row.seq);
        let newest_seq = page.events.last().map(|row| row.seq);
        let events = page
            .events
            .into_iter()
            .filter_map(
                |row| match TranscriptEvent::from_row(&row.kind, &row.payload) {
                    Ok(event) => Some(SavedEvent {
                        seq: row.seq,
                        at_ms: row.at_ms,
                        conversation: conversations.at(row.seq).to_string(),
                        event,
                    }),
                    Err(error) => {
                        log::warn!(
                            "thread {thread_id}: skipped unreadable {} row {}: {error}",
                            row.kind,
                            row.seq
                        );
                        None
                    }
                },
            )
            .collect();
        Ok(TranscriptPage {
            events,
            oldest_seq,
            newest_seq,
            has_older: page.has_older,
            has_newer: page.has_newer,
        })
    }

    /// The conversation showing now and the earlier ones the thread can go back to.
    pub fn conversations(&self, thread_id: &str) -> Result<ThreadConversations> {
        let steps = self.store.session_steps(thread_id)?;
        let seqs: Vec<i64> = steps.iter().map(|(seq, _)| *seq).collect();
        let boundaries: std::collections::HashSet<i64> = seqs.iter().copied().collect();
        let conversations = Self::decode_boundaries(thread_id, steps);
        let rows = self.store.conversation_rows(thread_id, &seqs)?;
        Ok(conversations::summarise(
            &conversations,
            rows.into_iter().map(|(seq, at_ms, payload)| Counted {
                seq,
                at_ms,
                boundary: boundaries.contains(&seq),
                user_text: payload.and_then(|payload| {
                    match TranscriptEvent::from_row(MESSAGE, &payload) {
                        Ok(TranscriptEvent::UserMessage(UserMessage::MessageChunk {
                            text,
                            ..
                        })) => Some(text),
                        _ => None,
                    }
                }),
            }),
        ))
    }

    /// Whether the thread is still on its first conversation: no new session was started in it
    /// and no earlier one resumed.
    pub fn on_first_conversation(&self, thread_id: &str) -> Result<bool> {
        Ok(self.store.session_steps(thread_id)?.is_empty())
    }

    /// The agent session to resume conversation `id` with; none starts the agent fresh. Errors
    /// for an id the thread doesn't have.
    pub fn session_to_resume(&self, thread_id: &str, id: &str) -> Result<Option<String>> {
        self.conversations_of(thread_id)?.session_of(id)
    }

    fn conversations_of(&self, thread_id: &str) -> Result<Conversations> {
        Ok(Self::decode_boundaries(
            thread_id,
            self.store.session_steps(thread_id)?,
        ))
    }

    fn decode_boundaries(thread_id: &str, steps: Vec<(i64, String)>) -> Conversations {
        Conversations::from_boundaries(steps.into_iter().filter_map(|(seq, payload)| {
            match TranscriptEvent::from_row(TOOL, &payload) {
                Ok(TranscriptEvent::Step(StepEvent::Step { step, .. })) => Some((seq, step)),
                Ok(_) => None,
                Err(error) => {
                    log::warn!(
                        "thread {thread_id}: skipped unreadable session step {seq}: {error}"
                    );
                    None
                }
            }
        }))
    }

    /// Looked up in the store the first time, without holding the map: every thread's appends
    /// and signals go through it, and a lookup that waited on the store stalled them all.
    fn current_conversation(&self, thread_id: &str) -> String {
        let forgotten = {
            let current = crate::sync::lock(&self.current);
            if let Some(id) = current.ids.get(thread_id) {
                return id.clone();
            }
            current.forgotten
        };
        let id = match self.conversations_of(thread_id) {
            Ok(conversations) => conversations.current().to_string(),
            Err(error) => {
                log::warn!("thread {thread_id}: reading its conversations failed: {error}");
                return FIRST_CONVERSATION.into();
            }
        };
        let mut current = crate::sync::lock(&self.current);
        if current.forgotten == forgotten {
            current.ids.insert(thread_id.to_string(), id.clone());
        }
        id
    }

    /// A session step was saved: the thread's current conversation is looked up again.
    fn forget_conversation(&self, thread_id: &str) {
        let mut current = crate::sync::lock(&self.current);
        current.ids.remove(thread_id);
        current.forgotten += 1;
    }

    /// Saves the event, then streams it with its `seq`. One that fails to save still streams,
    /// without a `seq`, so the thread on screen doesn't lose it; the error comes back.
    pub fn append(&self, thread_id: &str, event: impl Into<TranscriptEvent>) -> Result<i64> {
        let event = event.into();
        let saved = self.save(thread_id, &event);
        if event.begins_conversation() {
            self.forget_conversation(thread_id);
        }
        self.publish(
            thread_id,
            StreamedEvent {
                seq: saved.as_ref().ok().copied(),
                conversation: self.current_conversation(thread_id),
                event,
            },
        );
        saved
    }

    /// Streams an event without saving it; see the module docs for which these are.
    pub fn signal(&self, thread_id: &str, event: impl Into<TranscriptEvent>) {
        self.publish(
            thread_id,
            StreamedEvent {
                seq: None,
                conversation: self.current_conversation(thread_id),
                event: event.into(),
            },
        );
    }

    /// What a subscriber that fell `missed` events behind is sent instead of them.
    fn lagged(&self, thread_id: &str, missed: u64) -> StreamedEvent {
        StreamedEvent {
            seq: None,
            conversation: self.current_conversation(thread_id),
            event: TranscriptEvent::Lagged(StreamLagged::StreamLagged { missed }),
        }
    }

    pub fn record_step(&self, thread_id: &str, step: TimelineStep) -> Result<i64> {
        self.append(thread_id, TranscriptEvent::step(step))
    }

    #[cfg(test)]
    pub fn record_user_message(&self, thread_id: &str, text: &str) -> Result<i64> {
        self.append(thread_id, TranscriptEvent::user_message(text))
    }

    /// `record_user_message`, with the images and recordings sent with it.
    pub fn record_user_message_with(
        &self,
        thread_id: &str,
        text: &str,
        attachments: Vec<crate::message_media::MessageMedia>,
    ) -> Result<i64> {
        self.append(
            thread_id,
            TranscriptEvent::user_message_with(text, attachments),
        )
    }

    /// The next thing to send a subscriber of `thread_id`: what arrived, or, when it fell
    /// behind, word that it did. What was saved can be read back; the signals in between are
    /// gone. `None` once the stream is over.
    pub async fn next(
        &self,
        thread_id: &str,
        stream: &mut broadcast::Receiver<StreamedEvent>,
    ) -> Option<StreamedEvent> {
        match stream.recv().await {
            Ok(event) => Some(event),
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                Some(self.lagged(thread_id, missed))
            }
            Err(broadcast::error::RecvError::Closed) => None,
        }
    }

    /// What has already arrived for a subscriber of `thread_id`, without waiting: `None` once
    /// nothing is waiting (or the stream is over). A lag reads as `next` says it.
    pub fn try_next(
        &self,
        thread_id: &str,
        stream: &mut broadcast::Receiver<StreamedEvent>,
    ) -> Option<StreamedEvent> {
        match stream.try_recv() {
            Ok(event) => Some(event),
            Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                Some(self.lagged(thread_id, missed))
            }
            Err(_) => None,
        }
    }

    /// Everything appended or signalled to the thread from now on.
    pub fn subscribe(&self, thread_id: &str) -> broadcast::Receiver<StreamedEvent> {
        let mut streams = crate::sync::lock(&self.streams);
        streams
            .entry(thread_id.to_string())
            .or_insert_with(|| broadcast::channel(STREAM_CAP).0)
            .subscribe()
    }

    fn save(&self, thread_id: &str, event: &TranscriptEvent) -> Result<i64> {
        let kind = event
            .kind()
            .ok_or_else(|| Error::Store("a stream signal can't be saved".into()))?;
        let payload =
            serde_json::to_string(event).map_err(|error| Error::Store(error.to_string()))?;
        // A streamed chunk (one per token from some engines) joins a batch committed within
        // `BATCH_WINDOW`; anything else commits at once, after the chunks before it.
        if matches!(
            event,
            TranscriptEvent::Agent(AgentEvent::MessageChunk { .. })
        ) {
            self.store.append_chunk(thread_id, kind, &payload)
        } else {
            self.store.append_event(thread_id, kind, &payload)
        }
    }

    fn publish(&self, thread_id: &str, event: StreamedEvent) {
        let mut streams = crate::sync::lock(&self.streams);
        let Some(stream) = streams.get(thread_id) else {
            return;
        };
        if stream.send(event).is_err() {
            // Nobody is watching any more.
            streams.remove(thread_id);
        }
    }
}

#[cfg(test)]
pub fn with_threads(threads: &[&str]) -> Transcript {
    let store = Store::in_memory().unwrap();
    for id in threads {
        store
            .upsert_thread(&crate::store::types::ThreadRow::new(
                *id,
                "w1",
                crate::model::ThreadRole::Lead,
                "claude",
            ))
            .unwrap();
    }
    Transcript::new(store)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::engines::MessageRole;

    #[test]
    fn the_turn_ending_events_are_the_ones_saved_as_turn_ends() {
        for event in [
            HostEvent::TurnEnd {
                stop_reason: crate::model::StopReason::EndTurn,
                error: None,
            },
            HostEvent::EngineExited,
        ] {
            let event = TranscriptEvent::Host(event);
            let kind = serde_json::to_value(&event).unwrap()["type"].clone();
            assert!(
                TURN_ENDING_EVENTS.contains(&kind.as_str().unwrap()),
                "{kind}"
            );
            assert!([TURN_END, EXIT].contains(&event.kind().unwrap()));
        }
    }

    #[test]
    fn an_exit_saved_with_its_code_still_reads() {
        let saved: TranscriptEvent =
            serde_json::from_value(json!({ "type": "engineExited", "code": null })).unwrap();
        assert_eq!(saved, TranscriptEvent::Host(HostEvent::EngineExited));
    }

    fn rows(transcript: &Transcript) -> Vec<(String, Value)> {
        transcript
            .store
            .thread_events_after("t1", 0, 100)
            .unwrap()
            .into_iter()
            .map(|(_, kind, payload)| (kind, serde_json::from_str(&payload).unwrap()))
            .collect()
    }

    #[test]
    fn a_step_is_saved_as_a_tool_row_with_its_kind_and_display_text() {
        let transcript = with_threads(&["t1"]);
        transcript
            .record_step(
                "t1",
                TimelineStep::PrOpened {
                    number: 12,
                    branch: "feat/a".into(),
                    base: "main".into(),
                },
            )
            .unwrap();
        assert_eq!(
            rows(&transcript),
            [(
                "tool".to_string(),
                json!({
                    "type": "step",
                    "id": "pr-open-12",
                    "title": "Opened PR #12",
                    "detail": "feat/a → main",
                    "step": { "kind": "prOpened", "number": 12, "branch": "feat/a", "base": "main" },
                })
            )]
        );
    }

    #[test]
    fn every_kind_of_row_reads_back_as_the_event_written() {
        let events = [
            TranscriptEvent::step(TimelineStep::BranchSwitched {
                branch: "feat/b".into(),
                change: crate::timeline::BranchChange::AddedToStack {
                    on_top_of: "feat/a".into(),
                },
            }),
            TranscriptEvent::user_message("hi"),
            TranscriptEvent::briefing("review this"),
            AgentEvent::MessageChunk {
                role: MessageRole::Agent,
                text: "hello".into(),
            }
            .into(),
        ];
        for event in events {
            let text = serde_json::to_string(&event).unwrap();
            assert_eq!(
                serde_json::from_str::<TranscriptEvent>(&text).unwrap(),
                event
            );
        }
        let user = serde_json::to_value(TranscriptEvent::user_message("hi")).unwrap();
        assert_eq!(
            user,
            json!({ "type": "messageChunk", "role": "user", "text": "hi" })
        );
    }

    #[tokio::test]
    async fn subscribers_get_saved_events_with_their_seq_and_signals_without() {
        let transcript = with_threads(&["t1"]);
        let mut rx = transcript.subscribe("t1");
        transcript.record_user_message("t1", "go").unwrap();
        transcript.signal("t1", HostEvent::EngineExited);

        let first = rx.recv().await.unwrap();
        assert_eq!(first.seq, Some(1));
        assert_eq!(first.event, TranscriptEvent::user_message("go"));
        let second = rx.recv().await.unwrap();
        assert_eq!(second.seq, None);
        assert_eq!(rows(&transcript).len(), 1, "a signal isn't saved");
    }

    #[test]
    fn a_window_is_decoded_with_times_and_conversations_and_skips_unreadable_rows() {
        let transcript = with_threads(&["t1"]);
        transcript.record_user_message("t1", "first ask").unwrap();
        transcript
            .store
            .append_event("t1", "tool", "{not json")
            .unwrap();
        transcript
            .record_step(
                "t1",
                TimelineStep::SessionStarted {
                    ended_session: Some("s1".into()),
                },
            )
            .unwrap();
        transcript.record_user_message("t1", "second ask").unwrap();

        let page = transcript.window("t1", None, None, None).unwrap();
        let seen: Vec<_> = page
            .events
            .iter()
            .map(|saved| (saved.seq, saved.conversation.as_str()))
            .collect();
        assert_eq!(seen, [(1, "first"), (3, "after-3"), (4, "after-3")]);
        assert_eq!((page.oldest_seq, page.newest_seq), (Some(1), Some(4)));
        assert!(page.events[0].at_ms > 1_700_000_000_000);
        assert_eq!(
            page.events[0].event,
            TranscriptEvent::user_message("first ask")
        );

        let conversations = transcript.conversations("t1").unwrap();
        assert_eq!(conversations.current, "after-3");
        assert_eq!(conversations.current_starts_at, Some(4));
        assert_eq!(conversations.earlier.len(), 1);
        assert_eq!(
            conversations.earlier[0].first_prompt.as_deref(),
            Some("first ask")
        );
        assert_eq!(
            transcript
                .session_to_resume("t1", "first")
                .unwrap()
                .as_deref(),
            Some("s1")
        );
    }

    #[tokio::test]
    async fn streamed_events_carry_the_conversation_a_session_step_begins() {
        let transcript = with_threads(&["t1"]);
        let mut rx = transcript.subscribe("t1");
        transcript.record_user_message("t1", "go").unwrap();
        transcript
            .record_step(
                "t1",
                TimelineStep::SessionStarted {
                    ended_session: None,
                },
            )
            .unwrap();
        transcript.signal("t1", HostEvent::EngineExited);

        let conversations: Vec<_> = [
            rx.recv().await.unwrap(),
            rx.recv().await.unwrap(),
            rx.recv().await.unwrap(),
        ]
        .into_iter()
        .map(|streamed| streamed.conversation)
        .collect();
        assert_eq!(conversations, ["first", "after-2", "after-2"]);
    }

    /// `conversations` as it was: every row of the thread, read end to end.
    fn conversations_by_full_scan(transcript: &Transcript, thread_id: &str) -> ThreadConversations {
        let steps = transcript.store.session_steps(thread_id).unwrap();
        let boundaries: std::collections::HashSet<i64> =
            steps.iter().map(|(seq, _)| *seq).collect();
        let conversations = Transcript::decode_boundaries(thread_id, steps);
        let rows = transcript.store.message_rows(thread_id).unwrap();
        conversations::summarise(
            &conversations,
            rows.into_iter().map(|(seq, at_ms, payload)| Counted {
                seq,
                at_ms,
                boundary: boundaries.contains(&seq),
                user_text: payload.and_then(|payload| match serde_json::from_str(&payload) {
                    Ok(TranscriptEvent::UserMessage(UserMessage::MessageChunk {
                        text, ..
                    })) => Some(text),
                    _ => None,
                }),
            }),
        )
    }

    /// `conversations` reads only the rows a summary depends on; on transcripts of every shape
    /// it must say exactly what reading every row says.
    #[test]
    fn conversations_read_from_a_few_rows_match_reading_every_row() {
        let mut state: u64 = 0x2545_f491_4f6c_dd1d;
        let mut next = move |below: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % below
        };
        for case in 0..150 {
            let transcript = with_threads(&["t1"]);
            let mut conversation_ids = vec!["first".to_string()];
            let rows = 1 + next(60);
            for _ in 0..rows {
                let seq = match next(12) {
                    0..=2 => transcript
                        .record_user_message("t1", ["ask", "  ", "more", ""][next(4) as usize])
                        .unwrap(),
                    3..=5 => transcript
                        .append(
                            "t1",
                            AgentEvent::MessageChunk {
                                role: MessageRole::Agent,
                                text: "said".into(),
                            },
                        )
                        .unwrap(),
                    6 => transcript
                        .record_step("t1", TimelineStep::AgentPaused)
                        .unwrap(),
                    7 => transcript
                        .record_step(
                            "t1",
                            TimelineStep::SessionStarted {
                                ended_session: (next(2) == 0).then(|| format!("s{case}")),
                            },
                        )
                        .unwrap(),
                    8 => transcript
                        .record_step(
                            "t1",
                            TimelineStep::SessionResumed {
                                conversation: conversation_ids
                                    [next(conversation_ids.len() as u64) as usize]
                                    .clone(),
                                ended_session: None,
                            },
                        )
                        .unwrap(),
                    9 => transcript
                        .append("t1", TranscriptEvent::briefing("brief"))
                        .unwrap(),
                    10 => transcript
                        .store
                        .append_event("t1", "tool", "{not json")
                        .unwrap(),
                    _ => transcript
                        .append(
                            "t1",
                            HostEvent::TurnEnd {
                                stop_reason: crate::model::StopReason::EndTurn,
                                error: None,
                            },
                        )
                        .unwrap(),
                };
                conversation_ids.push(format!("after-{seq}"));
                // Rows saved in the same second tie on time, which the order must survive.
                let at = 1_700_000_000 + next(5) as i64 + seq / 4;
                transcript
                    .store
                    .execute(
                        "UPDATE thread_events SET created_at = datetime(?1, 'unixepoch')
                         WHERE thread_id = 't1' AND seq = ?2",
                        rusqlite::params![at, seq],
                    )
                    .unwrap();
            }
            assert_eq!(
                transcript.conversations("t1").unwrap(),
                conversations_by_full_scan(&transcript, "t1"),
                "case {case}"
            );
        }
        let empty = with_threads(&["t1"]);
        assert_eq!(
            empty.conversations("t1").unwrap(),
            conversations_by_full_scan(&empty, "t1")
        );
    }

    /// The conversation lookup no longer holds the map while it reads the store, so a session
    /// step saved meanwhile must win over what the lookup found.
    #[test]
    fn a_conversation_looked_up_across_a_session_step_is_not_kept() {
        let transcript = with_threads(&["t1"]);
        let forgotten = crate::sync::lock(&transcript.current).forgotten;
        transcript.forget_conversation("t1");
        assert_ne!(crate::sync::lock(&transcript.current).forgotten, forgotten);
        transcript.record_user_message("t1", "go").unwrap();
        assert_eq!(transcript.current_conversation("t1"), "first");
        let seq = transcript
            .record_step(
                "t1",
                TimelineStep::SessionStarted {
                    ended_session: None,
                },
            )
            .unwrap();
        assert_eq!(
            transcript.current_conversation("t1"),
            format!("after-{seq}")
        );
    }

    /// `CORMUX_BENCH_DB=/path/to/a/copy.db cargo test --release --lib conversations_timing --
    /// --ignored --nocapture`: reading the longest thread's conversations and a page of it.
    #[test]
    #[ignore = "benchmark; prints timings"]
    fn conversations_timing() {
        use std::time::Instant;
        let Ok(source) = std::env::var("CORMUX_BENCH_DB") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        std::fs::copy(source, &path).unwrap();
        let store = Store::open(&path, crate::state::RUST_MIGRATIONS).unwrap();
        let thread: String = store
            .with_read(|conn| {
                Ok(conn.query_row(
                    "SELECT thread_id FROM thread_events GROUP BY thread_id
                     ORDER BY COUNT(*) DESC LIMIT 1",
                    [],
                    |row| row.get(0),
                )?)
            })
            .unwrap();
        let transcript = Transcript::new(store);
        let time = |label: &str, f: &dyn Fn()| {
            f();
            let start = Instant::now();
            for _ in 0..10 {
                f();
            }
            eprintln!("{label}: {:?}", start.elapsed() / 10);
        };
        time("conversations", &|| {
            transcript.conversations(&thread).unwrap();
        });
        time("conversations, every row", &|| {
            conversations_by_full_scan(&transcript, &thread);
        });
        time("session steps", &|| {
            transcript.store.session_steps(&thread).unwrap();
        });
        time("newest page of 2000", &|| {
            transcript.window(&thread, None, None, None).unwrap();
        });
        time("  of which reading the rows", &|| {
            transcript
                .store
                .thread_event_page(&thread, None, None, None)
                .unwrap();
        });
        let rows = transcript
            .store
            .thread_event_page(&thread, None, None, None)
            .unwrap();
        time("  of which parsing the payloads", &|| {
            for row in &rows.events {
                std::hint::black_box(serde_json::from_str::<TranscriptEvent>(&row.payload).ok());
            }
        });
        time("  of which parsing them by kind", &|| {
            for row in &rows.events {
                std::hint::black_box(TranscriptEvent::from_row(&row.kind, &row.payload).ok());
            }
        });
        let page = transcript.window(&thread, None, None, None).unwrap();
        time("  then serialising it for the webview", &|| {
            std::hint::black_box(serde_json::to_vec(&page).unwrap());
        });
        eprintln!(
            "page: {} rows, {} KB of payload",
            rows.events.len(),
            rows.events
                .iter()
                .map(|row| row.payload.len())
                .sum::<usize>()
                / 1024
        );
    }

    /// Every saved kind, read by its kind, reads as the union reads it; and a row under the
    /// wrong kind still reads as it always did.
    #[test]
    fn reading_a_row_by_its_kind_reads_what_the_union_reads() {
        let events: Vec<TranscriptEvent> = vec![
            TranscriptEvent::step(TimelineStep::AgentPaused),
            TranscriptEvent::user_message("hi"),
            TranscriptEvent::briefing("brief"),
            TranscriptEvent::thread_reports(vec![ThreadReport {
                thread_id: "t2".into(),
                title: "w".into(),
                status: "idle".into(),
                body: "done".into(),
            }]),
            TranscriptEvent::wakeups(Vec::new()),
            AgentEvent::MessageChunk {
                role: MessageRole::Thought,
                text: "hmm".into(),
            }
            .into(),
            AgentEvent::SessionStarted {
                session_id: "s".into(),
            }
            .into(),
            AgentEvent::Plan {
                entries: Vec::new(),
            }
            .into(),
            AgentEvent::ToolCallUpdate {
                id: "c".into(),
                title: None,
                status: None,
                locations: Vec::new(),
                output: Some("ok".into()),
            }
            .into(),
            HostEvent::Usage {
                used_tokens: 1,
                context_size: 2,
                cost_usd: None,
            }
            .into(),
            HostEvent::CurrentTool {
                id: None,
                title: "t".into(),
            }
            .into(),
            HostEvent::TurnEnd {
                stop_reason: crate::model::StopReason::EndTurn,
                error: None,
            }
            .into(),
            HostEvent::EngineExited.into(),
            HostEvent::PromptsLanded {
                message_seqs: vec![3],
            }
            .into(),
        ];
        for event in events {
            let payload = serde_json::to_string(&event).unwrap();
            let kind = event.kind().unwrap();
            assert_eq!(TranscriptEvent::from_row(kind, &payload).unwrap(), event);
            assert_eq!(TranscriptEvent::from_row("tool", &payload).unwrap(), event);
        }
        assert!(TranscriptEvent::from_row("message", "{not json").is_err());
    }

    /// `CORMUX_BENCH_DB=/path/to/a/copy.db cargo test --release --lib every_saved_row --
    /// --ignored --nocapture`: every row of a real database reads by its kind as by the union.
    #[test]
    #[ignore = "reads a real database"]
    fn every_saved_row_reads_by_its_kind_as_by_the_union() {
        let Ok(source) = std::env::var("CORMUX_BENCH_DB") else {
            return;
        };
        let conn = rusqlite::Connection::open_with_flags(
            source,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut stmt = conn
            .prepare("SELECT kind, payload FROM thread_events")
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let (mut read, mut unreadable) = (0, 0);
        while let Some(row) = rows.next().unwrap() {
            let (kind, payload): (String, String) = (row.get(0).unwrap(), row.get(1).unwrap());
            let union = serde_json::from_str::<TranscriptEvent>(&payload).ok();
            let by_kind = TranscriptEvent::from_row(&kind, &payload).ok();
            assert_eq!(by_kind, union, "{kind}: {payload}");
            if union.is_some() {
                read += 1
            } else {
                unreadable += 1
            }
        }
        eprintln!("{read} rows read the same, {unreadable} unreadable either way");
    }

    #[test]
    fn a_signal_cannot_be_saved() {
        let transcript = with_threads(&["t1"]);
        let lagged = TranscriptEvent::Lagged(StreamLagged::StreamLagged { missed: 3 });
        assert!(transcript.append("t1", lagged).is_err());
    }
}
