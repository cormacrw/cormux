//! Locking that outlives a panic, and work that runs once however many ask for it at once.

use std::sync::{Mutex, MutexGuard};

/// Locks `mutex` even when a thread panicked while holding it: what it guards is still there,
/// and one panic shouldn't take every later caller down with it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// Work that several callers may start at once (a launch's fetch from its timer and from the
/// window's first focus) but that only needs doing once: a caller that finds it running waits
/// for that run to finish instead of starting another.
#[derive(Clone, Default)]
pub struct SingleFlight(std::sync::Arc<tokio::sync::Mutex<()>>);

impl SingleFlight {
    /// Runs `work`, or waits out the run already going and returns `None`.
    pub async fn run<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        match self.0.try_lock() {
            Ok(_running) => Some(work.await),
            Err(_) => {
                let _finished = self.0.lock().await;
                None
            }
        }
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
}
