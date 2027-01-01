//! What a thread's agent can do about its own thread and how the user hears from it: tell the
//! user something, rename the thread, and snooze it. Each acts only on the calling thread.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::feedback::{NotificationPayload, ToastPart, ToastRaisedPayload, ToastTone};
use crate::state::AppState;
use crate::store::types::ThreadRow;

/// Shortest gap between two notifications from one thread.
const NOTIFY_GAP_MS: i64 = 30_000;
const MESSAGE_LIMIT: usize = 300;
const TITLE_LIMIT: usize = 80;

/// When each thread last told the user something.
#[derive(Default)]
pub struct ThreadControls {
    notified: Mutex<HashMap<String, i64>>,
}

impl ThreadControls {
    /// Claims a notification for `thread_id` now, or says how long until it may send one.
    fn claim(&self, thread_id: &str, now: i64) -> std::result::Result<(), i64> {
        let Ok(mut notified) = self.notified.lock() else {
            return Ok(());
        };
        if let Some(last) = notified.get(thread_id)
            && now - last < NOTIFY_GAP_MS
        {
            return Err(NOTIFY_GAP_MS - (now - last));
        }
        notified.insert(thread_id.to_string(), now);
        Ok(())
    }
}

fn caller(state: &AppState, thread_id: &str) -> Result<ThreadRow> {
    state
        .store
        .thread_by_id(thread_id)?
        .ok_or_else(|| Error::Mcp(format!("unknown thread {thread_id}")))
}

fn limited(text: String, limit: usize, what: &str) -> Result<String> {
    if text.chars().count() > limit {
        return Err(Error::Mcp(format!(
            "{what} must be at most {limit} characters"
        )));
    }
    Ok(text)
}

/// A desktop notification when the window isn't in front, and a toast in it, both opening the
/// thread; a paired phone gets both through the runner's feed.
pub async fn notify_user(state: &AppState, thread_id: &str, message: String) -> Result<Value> {
    let message = limited(message, MESSAGE_LIMIT, "message")?;
    let thread = caller(state, thread_id)?;
    if let Err(wait_ms) = state
        .thread_controls
        .claim(thread_id, crate::time::unix_ms())
    {
        return Err(Error::Mcp(format!(
            "this thread notified the user moments ago; wait {}s before the next",
            (wait_ms + 999) / 1000
        )));
    }
    let title = state
        .workspaces
        .get(&thread.workspace_id)
        .await
        .map(|workspace| workspace.name)
        .unwrap_or_else(|_| thread.title.clone());
    state.out.notification(NotificationPayload {
        body: format!("{title}: {message}"),
        workspace_id: Some(thread.workspace_id.clone()),
        thread_id: Some(thread.id.clone()),
        opens_findings: false,
    });
    state.out.toast(ToastRaisedPayload {
        tone: ToastTone::Default,
        parts: vec![
            ToastPart::text(format!("{title}: ")),
            ToastPart::text(message),
        ],
        workspace_id: Some(thread.workspace_id),
        thread_id: Some(thread.id),
        opens_findings: false,
    });
    Ok(json!({ "notified": true }))
}

pub async fn set_title(state: &AppState, thread_id: &str, title: String) -> Result<Value> {
    let title = limited(title, TITLE_LIMIT, "title")?;
    let thread = caller(state, thread_id)?;
    let renamed = state
        .workspaces
        .rename(&thread.workspace_id, &title)
        .await?;
    state.out.changed();
    Ok(json!({ "title": renamed.name }))
}

/// Puts the calling thread away until a time, or brings it back with `clear`.
pub fn snooze(
    state: &AppState,
    thread_id: &str,
    in_minutes: Option<f64>,
    at: Option<&str>,
    clear: bool,
) -> Result<Value> {
    let thread = caller(state, thread_id)?;
    let until = if clear {
        None
    } else {
        let now = crate::time::unix_ms();
        Some(match (in_minutes, at) {
            (Some(minutes), None) if minutes.is_finite() && minutes >= 1.0 => {
                now + (minutes * 60_000.0) as i64
            }
            (None, Some(at)) => crate::time::parse_iso_ms(at)
                .filter(|until| *until > now)
                .ok_or_else(|| {
                    Error::Mcp(format!(
                        "at must be a future ISO 8601 time with a Z or an offset, not {at}"
                    ))
                })?,
            _ => {
                return Err(Error::Mcp(
                    "give in_minutes (at least 1) or at, or clear to unsnooze".into(),
                ));
            }
        })
    };
    crate::snooze::set(state, &thread.workspace_id, until)
        .map_err(|error| Error::Mcp(error.to_string()))?;
    Ok(match until {
        Some(until) => json!({ "snoozedUntil": crate::time::iso_at_ms(until) }),
        None => json!({ "snoozed": false }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_can_notify_once_per_gap() {
        let controls = ThreadControls::default();
        assert!(controls.claim("t1", 1_000).is_ok());
        assert_eq!(controls.claim("t1", 11_000), Err(20_000));
        assert!(controls.claim("t2", 11_000).is_ok());
        assert!(controls.claim("t1", 1_000 + NOTIFY_GAP_MS).is_ok());
    }
}
