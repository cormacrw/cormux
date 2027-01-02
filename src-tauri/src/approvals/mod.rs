//! Approvals waiting on the user, from the agent asking to the user answering: the stored row
//! (what the card shows) and the engine's waiter change together, so a card never reads as
//! answered while its agent still waits, or as waiting once its agent has stopped.

pub mod commands;
mod payload;
mod store;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, MutexGuard};

use tokio::sync::oneshot;

#[cfg(test)]
pub use payload::QUESTION_TOOL;
pub use store::ApprovalRow;
pub use store::on_restart;
pub(crate) use store::visible as visible_in;

use crate::bus::{Bus, DomainEvent};
use crate::engines::PermissionRequest;
use crate::error::{Error, Result};
use crate::model::ApprovalStatus;
use crate::settings::Settings;
use crate::store::Store;
use crate::transcript::{HostEvent, Transcript};
use crate::usage_log::{self, ApprovalOutcome, UsageEvent};

/// Only the user can answer a question, so no setting lets one through.
fn asks_user(settings: &Settings, request: &PermissionRequest) -> bool {
    !request.questions.is_empty() || !settings.run_everything
}

/// What the engine is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approved,
    Denied {
        message: String,
    },
    /// Answers to the agent's questions, keyed by question text.
    Answered {
        answers: BTreeMap<String, String>,
    },
}

/// What the user said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Deny { reason: Option<String> },
    Answers(BTreeMap<String, String>),
}

impl Answer {
    /// The answer to a yes-or-no card; `deny_reason` only counts when it's a no.
    pub fn decision(approved: bool, deny_reason: Option<String>) -> Self {
        if approved {
            Self::Approve
        } else {
            Self::Deny {
                reason: deny_reason,
            }
        }
    }
}

pub struct ApprovalBroker {
    store: Store,
    transcript: Transcript,
    bus: Bus,
    /// Keyed by approval id. Held while a row changes, so the two never disagree.
    waiting: Mutex<HashMap<String, Waiter>>,
}

struct Waiter {
    thread_id: String,
    /// The engine launch that asked; see `ThreadRuntime::is_current`.
    engine: u64,
    decided: oneshot::Sender<ApprovalDecision>,
    /// For the usage log: what was asked about, and when.
    tool: String,
    asked_ms: i64,
}

impl ApprovalBroker {
    pub fn new(store: Store, transcript: Transcript, bus: Bus) -> Self {
        Self {
            store,
            transcript,
            bus,
            waiting: Mutex::new(HashMap::new()),
        }
    }

    /// The waiters, even after a panic while they were held: each entry is whole, and dropping
    /// them all would leave every open card unanswerable.
    fn waiting(&self) -> MutexGuard<'_, HashMap<String, Waiter>> {
        crate::sync::lock(&self.waiting)
    }

    /// The decision for `request`: at once if the settings as they are now let it through,
    /// otherwise once the user answers. The receiver closes unanswered if `engine`'s turn ends first. A request whose
    /// card can't be saved is denied at once, since nothing would be shown to answer it.
    pub fn request(
        &self,
        thread_id: &str,
        engine: u64,
        request: &PermissionRequest,
    ) -> oneshot::Receiver<ApprovalDecision> {
        let (decided, decision) = oneshot::channel();
        let (card, tool) = payload::card(request);
        let asks = asks_user(&Settings::load(&self.store), request);
        usage_log::record(
            &self.store,
            UsageEvent::ApprovalRequested {
                thread_id: thread_id.to_string(),
                tool: tool.to_string(),
                question: !request.questions.is_empty(),
                auto_approved: !asks,
            },
        );
        if !asks {
            self.transcript
                .signal(thread_id, payload::event(request, card, true));
            let _ = decided.send(ApprovalDecision::Approved);
            return decision;
        }
        {
            let mut waiting = self.waiting();
            if let Err(error) =
                self.store
                    .insert_pending_approval(&request.id, thread_id, tool, &card)
            {
                log::warn!("saving {thread_id}'s approval {}: {error}", request.id);
                let _ = decided.send(ApprovalDecision::Denied {
                    message: "Cormux couldn't record this request, so it can't be answered.".into(),
                });
                return decision;
            }
            waiting.insert(
                request.id.clone(),
                Waiter {
                    thread_id: thread_id.to_string(),
                    engine,
                    decided,
                    tool: tool.to_string(),
                    asked_ms: crate::time::unix_ms(),
                },
            );
            if let Err(error) = self
                .transcript
                .append(thread_id, payload::event(request, card, false))
            {
                log::warn!("recording {thread_id}'s approval {}: {error}", request.id);
            }
        }
        self.transcript.signal(
            thread_id,
            HostEvent::CurrentTool {
                id: request.tool_call_id.clone(),
                title: request.tool.clone(),
            },
        );
        self.bus.publish(DomainEvent::ApprovalRequested {
            thread_id: thread_id.to_string(),
            approval_id: request.id.clone(),
            tool: tool.to_string(),
        });
        decision
    }

    /// `engine` stopped waiting (its turn ended, or it exited), so its open requests are denied
    /// and their waiters dropped, and the cards stop asking. Another engine's, such as the one
    /// that replaced it on the same thread, stay open.
    pub fn cancel_for_engine(&self, engine: u64) {
        let mut waiting = self.waiting();
        let ids: Vec<String> = waiting
            .iter()
            .filter(|(_, waiter)| waiter.engine == engine)
            .map(|(id, _)| id.clone())
            .collect();
        let mut threads = std::collections::BTreeMap::<String, u32>::new();
        for id in ids {
            let Some(waiter) = waiting.remove(&id) else {
                continue;
            };
            if let Err(error) = self
                .store
                .decide_approval(&id, ApprovalStatus::Denied, None)
            {
                log::warn!("denying approval {id}: {error}");
            }
            *threads.entry(waiter.thread_id).or_default() += 1;
        }
        for (thread_id, count) in threads {
            usage_log::record(
                &self.store,
                UsageEvent::ApprovalsCancelled {
                    thread_id: thread_id.clone(),
                    count,
                },
            );
            self.bus
                .publish(DomainEvent::ApprovalsCancelled { thread_id });
        }
    }

    /// Records the user's answer and hands it to the waiting engine. An answer to a request
    /// nothing waits on any more is refused, and the card stops asking.
    pub fn resolve(&self, id: &str, answer: Answer) -> Result<()> {
        let mut waiting = self.waiting();
        let row = self
            .store
            .get_approval(id)?
            .ok_or_else(|| Error::Approval(format!("unknown approval {id}")))?;
        if row.status != ApprovalStatus::Pending {
            return Err(Error::Approval("approval already decided".into()));
        }
        let Some(waiter) = waiting.remove(id) else {
            self.store
                .decide_approval(id, ApprovalStatus::Denied, None)?;
            return Err(Error::Approval(
                "the agent is no longer waiting for this answer".into(),
            ));
        };
        let mut card = row.payload;
        if let Some(card) = &mut card {
            card.resolved_at_ms = Some(crate::time::unix_ms());
        }
        let outcome = match &answer {
            Answer::Approve => ApprovalOutcome::Approved,
            Answer::Deny { .. } => ApprovalOutcome::Denied,
            Answer::Answers(_) => ApprovalOutcome::Answered,
        };
        let (status, decision) = match answer {
            Answer::Approve => (ApprovalStatus::Approved, ApprovalDecision::Approved),
            Answer::Deny { reason } => {
                let reason = reason.filter(|reason| !reason.trim().is_empty());
                if let Some(card) = &mut card {
                    card.deny_reason = reason.clone();
                }
                let message = reason.unwrap_or_else(|| "Denied by user".into());
                (ApprovalStatus::Denied, ApprovalDecision::Denied { message })
            }
            Answer::Answers(answers) => {
                if let Some(card) = &mut card {
                    card.answers = answers.clone();
                }
                (
                    ApprovalStatus::Approved,
                    ApprovalDecision::Answered { answers },
                )
            }
        };
        // An unreadable card keeps what's stored rather than lose it to a rewrite.
        if let Err(error) = self.store.decide_approval(id, status, card.as_ref()) {
            waiting.insert(id.to_string(), waiter);
            return Err(error);
        }
        usage_log::record(
            &self.store,
            UsageEvent::ApprovalAnswered {
                thread_id: waiter.thread_id.clone(),
                tool: waiter.tool.clone(),
                decision: outcome,
                wait_ms: u64::try_from(crate::time::unix_ms() - waiter.asked_ms).ok(),
            },
        );
        if waiter.decided.send(decision).is_err() {
            log::warn!("approval {id} was answered after its engine stopped reading");
        }
        Ok(())
    }

    /// Approvals waiting on the user, which the dock badge shows. The notifier asks after every
    /// state change, so this counts the waiters rather than query the table: a pending row and
    /// its waiter are written together under the waiters' lock (see `request`, `resolve` and
    /// `cancel_for_engine`), and the restart that denies every pending row leaves none waiting.
    /// The one way they part is a failed write: a row left pending that nothing can answer, which
    /// the badge doesn't count.
    pub fn pending_count(&self) -> usize {
        self.waiting().len()
    }
}

#[cfg(test)]
mod tests;
