//! Locking that outlives a panic.

use std::sync::{Mutex, MutexGuard};

/// Locks `mutex` even when a thread panicked while holding it: what it guards is still there,
/// and one panic shouldn't take every later caller down with it.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}
