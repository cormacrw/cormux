use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::{Error, Result};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MemorySample {
    pub total_bytes: u64,
}

/// Sampled resident memory of Cormux and every process it started (its engines, setup and apps).
/// The webview's content process is an XPC service rather than a child, so it isn't counted.
#[derive(Clone)]
pub struct Metrics {
    latest: Arc<Mutex<Option<MemorySample>>>,
}

impl Metrics {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(None)),
        }
    }

    /// The last reading, for readers that shouldn't pay for a walk of the process tree.
    pub fn latest(&self) -> Option<MemorySample> {
        self.latest.lock().ok()?.clone()
    }

    pub fn sample(&self) -> Result<MemorySample> {
        let sample = MemorySample {
            total_bytes: tree_memory(std::process::id()),
        };
        if let Ok(mut latest) = self.latest.lock() {
            *latest = Some(sample.clone());
        }
        Ok(sample)
    }
}

/// `root`'s resident memory and all its descendants'.
fn tree_memory(root: u32) -> u64 {
    crate::process_tree::descendants(&[root])
        .into_iter()
        .chain([root])
        .filter_map(crate::process_tree::resident_bytes)
        .fold(0u64, u64::saturating_add)
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new()
    }
}

const SAMPLE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(4);
/// Nobody reads the sidebar label while the window is in the background, so only every 60s.
const BACKGROUND_TICKS: u32 = 15;

pub fn start(
    state: &AppState,
    focused: impl Fn() -> bool + Send + 'static,
    publish: impl Fn(MemorySample) + Send + 'static,
) {
    let state = state.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(SAMPLE_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut ticks = 0u32;
        loop {
            interval.tick().await;
            ticks = ticks.wrapping_add(1);
            if !focused() && !ticks.is_multiple_of(BACKGROUND_TICKS) {
                continue;
            }
            match sample_processes(&state).await {
                Ok(sample) => publish(sample),
                Err(error) => log::warn!("memory sample failed: {error}"),
            }
        }
    });
}

/// Walks every process on the machine, so it stays off the main thread and the async workers.
pub async fn sample_processes(state: &AppState) -> Result<MemorySample> {
    let metrics = state.metrics.clone();
    tokio::task::spawn_blocking(move || metrics.sample())
        .await
        .map_err(|error| Error::Metrics(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_this_process() {
        let metrics = Metrics::new();
        let sample = metrics.sample().unwrap();
        assert!(sample.total_bytes > 0);
        assert_eq!(metrics.latest().unwrap().total_bytes, sample.total_bytes);
    }

    #[test]
    fn counts_a_child_in_its_parents_tree() {
        // A shell with a child of its own, so nothing else this test process runs is in its tree.
        let mut shell = std::process::Command::new("/bin/sh")
            .args(["-c", "sleep 5 & wait"])
            .spawn()
            .unwrap();
        for _ in 0..200 {
            if !crate::process_tree::descendants(&[shell.id()]).is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let own = crate::process_tree::resident_bytes(shell.id()).unwrap_or(0);
        let tree = tree_memory(shell.id());
        shell.kill().unwrap();
        shell.wait().unwrap();
        assert!(own > 0);
        assert!(tree > own, "the shell's sleep is counted: {tree} vs {own}");
    }

    /// What a sample costs: the walk of Cormux's own tree against the scan of every process it
    /// replaced. `cargo test --release -- --ignored --nocapture sample_cost`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn sample_cost() {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let runs = 50;
        let started = std::time::Instant::now();
        let mut system = System::new();
        for _ in 0..runs {
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_memory(),
            );
        }
        let scan = started.elapsed() / runs;
        let started = std::time::Instant::now();
        for _ in 0..runs {
            tree_memory(std::process::id());
        }
        let walk = started.elapsed() / runs;
        println!(
            "processes on the machine: {}; every process: {scan:?}; own tree: {walk:?}",
            system.processes().len()
        );
    }
}
