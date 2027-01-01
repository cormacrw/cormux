//! Locking that outlives a panic, and work that runs once however many ask for it at once.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Locks `mutex` even when a thread panicked while holding it: what it guards is still there,
/// and one panic shouldn't take every later caller down with it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// Work that several callers may start at once (a launch's fetch from its timer and from the
/// window's first focus) but that only needs doing once.
#[derive(Clone, Default)]
pub struct SingleFlight(Arc<Flight>);

#[derive(Default)]
struct Flight {
    running: tokio::sync::Mutex<()>,
    /// Runs begun, counted just before each one's work starts.
    started: AtomicU64,
}

impl SingleFlight {
    /// Runs `work`, or waits out the run already going and returns `None`: for a caller with
    /// nothing new to tell it (a timer, a focus), which the run in flight answers as well.
    pub async fn run<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        match self.0.running.try_lock() {
            Ok(_running) => Some(self.begin(work).await),
            Err(_) => {
                let _finished = self.0.running.lock().await;
                None
            }
        }
    }

    /// Runs `work` so that it starts after this call: for a caller that just changed what the
    /// work reads (a repo added), which a run already going began too early to see. Callers
    /// that arrive during a run share one run after it; `None` for those another ran for.
    pub async fn run_after<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let arrived = self.0.started.load(Ordering::SeqCst);
        let _running = self.0.running.lock().await;
        // With the lock held, every run begun is over: one begun since this call arrived
        // started after it, and answers for it.
        if self.0.started.load(Ordering::SeqCst) != arrived {
            return None;
        }
        Some(self.begin(work).await)
    }

    async fn begin<T>(&self, work: impl Future<Output = T>) -> T {
        self.0.started.fetch_add(1, Ordering::SeqCst);
        work.await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn callers_at_once_share_one_run() {
        let flight = SingleFlight::default();
        let runs = AtomicUsize::new(0);
        let work = || async {
            runs.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        };
        let (first, second) = tokio::join!(flight.run(work()), flight.run(work()));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert!(first.is_some() && second.is_none());
        assert!(
            flight.run(work()).await.is_some(),
            "a later call runs again"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 2);
    }

    /// Bug: a PR sync asked for after adding a repo joined the sync already going, which had
    /// read the repo list before the add, so the new repo's PRs waited for the next sync.
    /// Such a caller now gets a run that starts after it, shared by all who came meanwhile.
    #[tokio::test]
    async fn a_caller_mid_run_gets_one_run_that_starts_after_it() {
        use std::sync::atomic::AtomicU32;
        let flight = SingleFlight::default();
        let repos = AtomicU32::new(1);
        let seen = Mutex::new(Vec::new());
        let runs = AtomicUsize::new(0);
        let work = || async {
            runs.fetch_add(1, Ordering::SeqCst);
            let read = repos.load(Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            lock(&seen).push(read);
        };
        let later = || async {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            repos.store(2, Ordering::SeqCst);
            flight.run_after(work()).await
        };
        let (first, second, third) = tokio::join!(flight.run(work()), later(), later());
        assert!(first.is_some());
        assert_eq!(
            [second.is_some(), third.is_some()]
                .iter()
                .filter(|ran| **ran)
                .count(),
            1,
            "the two who came mid-run share one run"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 2);
        assert_eq!(*lock(&seen), [1, 2], "the last run saw the second repo");

        assert!(
            flight.run_after(work()).await.is_some(),
            "alone, it just runs"
        );
        assert_eq!(runs.load(Ordering::SeqCst), 3);
    }
}
