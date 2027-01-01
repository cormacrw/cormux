use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;
use tauri::ipc::Channel;
use tokio::sync::watch;

use crate::error::Result;
use crate::git::WorktreeDiff;
use crate::process::LogEntry;
use crate::state::AppState;
use crate::transcript::StreamedEvent;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PtyChunk {
    pub workspace_id: String,
    pub entry: LogEntry,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffUpdate {
    pub workspace_id: String,
    /// Shared with the engine's stored diff, which can be megabytes: serialised, not copied.
    pub diff: Option<Arc<WorktreeDiff>>,
}

/// High-volume ordered stream of normalised agent events for one thread, in batches: each
/// message holds every event that arrived while the last was being sent, oldest first.
#[tauri::command]
#[specta::specta]
pub fn subscribe_agent_events(
    thread_id: String,
    channel: Channel<Vec<StreamedEvent>>,
    state: State<'_, AppState>,
    subs: State<'_, Subscriptions>,
) -> Result<u32> {
    Ok(stream_agent_events(&state, &subs, thread_id, channel))
}

/// High-volume ordered stream of PTY output for a workspace's run/setup log.
#[tauri::command]
#[specta::specta]
pub fn subscribe_pty(
    workspace_id: String,
    channel: Channel<PtyChunk>,
    state: State<'_, AppState>,
    subs: State<'_, Subscriptions>,
) -> Result<u32> {
    Ok(stream_pty(&state, &subs, workspace_id, channel))
}

/// High-volume ordered stream of live diff updates for a worktree.
#[tauri::command]
#[specta::specta]
pub async fn subscribe_diffs(
    workspace_id: String,
    channel: Channel<DiffUpdate>,
    state: State<'_, AppState>,
    subs: State<'_, Subscriptions>,
) -> Result<u32> {
    Ok(stream_diffs(&state, &subs, workspace_id, channel).await)
}

/// Stop the background task behind a `subscribe_*` channel.
#[tauri::command]
#[specta::specta]
pub fn unsubscribe(id: u32, subs: State<'_, Subscriptions>) -> Result<()> {
    subs.cancel(id);
    Ok(())
}

/// Live channel subscriptions, so the webview can stop the task feeding a channel.
#[derive(Clone, Default)]
pub struct Subscriptions {
    next_id: Arc<AtomicU32>,
    live: Arc<Mutex<HashMap<u32, watch::Sender<bool>>>>,
}

impl Subscriptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a stream task; it should exit once the returned handle reports stopped.
    pub fn register(&self) -> SubscriptionHandle {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = watch::channel(false);
        self.live.lock().unwrap().insert(id, tx);
        SubscriptionHandle {
            id,
            rx,
            subs: self.clone(),
        }
    }

    pub fn cancel(&self, id: u32) {
        if let Some(tx) = self.live.lock().unwrap().remove(&id) {
            let _ = tx.send(true);
        }
    }

    /// For a webview (re)loading: its old page can't unsubscribe, and sending to its channels
    /// still succeeds, so nothing else would stop their tasks.
    pub fn cancel_all(&self) {
        for (_, tx) in self.live.lock().unwrap().drain() {
            let _ = tx.send(true);
        }
    }

    #[cfg(test)]
    fn live_count(&self) -> usize {
        self.live.lock().unwrap().len()
    }
}

/// Owned by the stream task; dropping it unregisters the subscription.
pub struct SubscriptionHandle {
    pub id: u32,
    rx: watch::Receiver<bool>,
    subs: Subscriptions,
}

impl SubscriptionHandle {
    pub fn is_stopped(&self) -> bool {
        *self.rx.borrow() || self.rx.has_changed().is_err()
    }

    pub async fn stopped(&mut self) {
        let _ = self.rx.wait_for(|stopped| *stopped).await;
    }
}

impl Drop for SubscriptionHandle {
    fn drop(&mut self) {
        self.subs.live.lock().unwrap().remove(&self.id);
    }
}

/// Events sent to the webview in one message at most: the stream's own capacity.
const AGENT_EVENT_BATCH: usize = 256;

fn stream_agent_events(
    state: &AppState,
    subs: &Subscriptions,
    thread_id: String,
    channel: Channel<Vec<StreamedEvent>>,
) -> u32 {
    let transcript = state.transcript.clone();
    let rx = transcript.subscribe(&thread_id);
    let sub = subs.register();
    let id = sub.id;
    tauri::async_runtime::spawn(feed_agent_events(
        transcript,
        thread_id,
        rx,
        sub,
        move |batch| channel.send(batch).is_ok(),
    ));
    id
}

/// Waits for the next event, then takes every one already behind it, so a burst (a token
/// stream, a page of tool results) crosses to the webview as one message instead of one each.
/// Nothing waits to fill a batch: a lone event goes at once.
async fn feed_agent_events(
    transcript: crate::transcript::Transcript,
    thread_id: String,
    mut rx: tokio::sync::broadcast::Receiver<StreamedEvent>,
    mut sub: SubscriptionHandle,
    mut send: impl FnMut(Vec<StreamedEvent>) -> bool,
) {
    loop {
        let event = tokio::select! {
            _ = sub.stopped() => return,
            event = transcript.next(&thread_id, &mut rx) => event,
        };
        let Some(event) = event else {
            return;
        };
        let mut batch = vec![event];
        while batch.len() < AGENT_EVENT_BATCH
            && let Some(event) = transcript.try_next(&thread_id, &mut rx)
        {
            batch.push(event);
        }
        if !send(batch) {
            return;
        }
    }
}

fn stream_pty(
    state: &AppState,
    subs: &Subscriptions,
    workspace_id: String,
    channel: Channel<PtyChunk>,
) -> u32 {
    let process = state.process.clone();
    let sub = subs.register();
    let id = sub.id;
    tauri::async_runtime::spawn(async move {
        // From the start, so reopening the Output tab shows what already ran.
        let mut cursor = 0;
        let activity = process.activity(&workspace_id);
        let mut sub = sub;
        'feed: while !sub.is_stopped() {
            // Armed first, so a line landing just after the read still wakes this loop.
            let woken = activity.notified();
            tokio::pin!(woken);
            woken.as_mut().enable();
            // Run and setup sessions are forwarded into the workspace log by their monitors.
            for line in process.log_since(&workspace_id, &mut cursor) {
                let chunk = PtyChunk {
                    workspace_id: workspace_id.clone(),
                    entry: line,
                };
                if channel.send(chunk).is_err() {
                    break 'feed;
                }
            }
            tokio::select! {
                () = woken => {}
                () = sub.stopped() => break,
            }
            // Lets a burst of output arrive as one batch.
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
    });
    id
}

async fn stream_diffs(
    state: &AppState,
    subs: &Subscriptions,
    workspace_id: String,
    channel: Channel<DiffUpdate>,
) -> u32 {
    if let Err(error) = crate::changes::load(state, &workspace_id).await {
        log::warn!("diff watch for {workspace_id} failed: {error}");
    }
    let diffs = state.diffs.clone();
    let mut sub = subs.register();
    let id = sub.id;
    let subscription = diffs.subscribe(&workspace_id);
    let mut updates = diffs.updates();
    tauri::async_runtime::spawn(async move {
        let _subscription = subscription;
        let mut last = None;
        loop {
            if let Some(diff) = diffs.latest(&workspace_id)
                && !last.as_ref().is_some_and(|sent| Arc::ptr_eq(sent, &diff))
            {
                let update = DiffUpdate {
                    workspace_id: workspace_id.clone(),
                    diff: Some(diff.clone()),
                };
                if channel.send(update).is_err() {
                    break;
                }
                last = Some(diff);
            }
            tokio::select! {
                _ = updates.changed() => {}
                () = sub.stopped() => break,
            }
        }
    });
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancel_stops_and_unregisters() {
        let subs = Subscriptions::new();
        let mut handle = subs.register();
        assert!(!handle.is_stopped());
        assert_eq!(subs.live_count(), 1);
        subs.cancel(handle.id);
        assert!(handle.is_stopped());
        handle.stopped().await;
        drop(handle);
        assert_eq!(subs.live_count(), 0);
    }

    /// Bug: a webview reload left every stream task running, since sending to the old page's
    /// channels still succeeds.
    #[tokio::test]
    async fn a_page_load_stops_every_subscription() {
        let subs = Subscriptions::new();
        let mut handles = [subs.register(), subs.register()];
        subs.cancel_all();
        assert_eq!(subs.live_count(), 0);
        for handle in &mut handles {
            assert!(handle.is_stopped());
            handle.stopped().await;
        }
        assert!(!subs.register().is_stopped());
    }

    /// Bug: every agent event was its own message to the webview, so a burst of streamed
    /// tokens cost one IPC message each.
    #[tokio::test]
    async fn a_burst_of_agent_events_crosses_as_one_batch_and_a_lone_one_at_once() {
        let transcript = crate::transcript::with_threads(&["t1"]);
        let subs = Subscriptions::new();
        let rx = transcript.subscribe("t1");
        for index in 0..100 {
            transcript.signal(
                "t1",
                crate::transcript::HostEvent::CurrentTool {
                    id: None,
                    title: format!("step {index}"),
                },
            );
        }
        let (sent, mut batches) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(feed_agent_events(
            transcript.clone(),
            "t1".into(),
            rx,
            subs.register(),
            move |batch| sent.send(batch).is_ok(),
        ));
        let first = batches.recv().await.unwrap();
        assert_eq!(first.len(), 100, "the burst is one message");

        transcript.record_user_message("t1", "later").unwrap();
        let lone = tokio::time::timeout(std::time::Duration::from_secs(1), batches.recv())
            .await
            .expect("a lone event goes at once")
            .unwrap();
        assert_eq!(lone.len(), 1);
        assert_eq!(lone[0].seq, Some(1));
    }

    #[test]
    fn dropping_handle_unregisters() {
        let subs = Subscriptions::new();
        let handle = subs.register();
        drop(handle);
        assert_eq!(subs.live_count(), 0);
    }
}
