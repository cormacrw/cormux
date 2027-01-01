//! The store's one writing connection, and the group commit streamed chunks go through.
//!
//! A streamed chunk (Codex and Antigravity send one per token) used to be a commit of its own:
//! each wrote every page it touched to the WAL again, about 20 KB, and took 50–120 µs. Chunks now
//! go into a batch: the first opens a transaction, the rest join it, and it commits once
//! [`BATCH_WINDOW`] has passed since it opened, or sooner, as soon as anything else is written
//! (any other write commits it first) or something reads the transcript (see
//! [`Store::commit_batch`]). A chunk still gets its `seq` at once, and still streams to the
//! webview at once: only the commit waits. A crash loses at most the open batch.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use rusqlite::Connection;

use crate::error::{Error, Result};

/// The longest a streamed chunk waits to be committed.
pub const BATCH_WINDOW: Duration = Duration::from_millis(100);

pub struct Writer {
    conn: Connection,
    /// When the open batch began; `None` when no batch is open.
    batch_since: Option<Instant>,
}

impl Writer {
    /// Commits the open batch, if there is one. A batch that SQLite already rolled back (a
    /// failure that aborts the transaction does) has nothing left to commit.
    fn commit(&mut self) -> Result<()> {
        if self.batch_since.take().is_none() || self.conn.is_autocommit() {
            return Ok(());
        }
        if let Err(error) = self.conn.execute_batch("COMMIT") {
            if !self.conn.is_autocommit() {
                let _ = self.conn.execute_batch("ROLLBACK");
            }
            return Err(error.into());
        }
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Err(error) = self.commit() {
            log::warn!("committing the last streamed chunks: {error}");
        }
    }
}

pub struct Shared {
    writer: Mutex<Writer>,
    /// Told when a batch opens, so the committer knows when to wake.
    opened: Condvar,
}

impl Shared {
    pub fn new(conn: Connection) -> Arc<Self> {
        let shared = Arc::new(Self {
            writer: Mutex::new(Writer {
                conn,
                batch_since: None,
            }),
            opened: Condvar::new(),
        });
        start_committer(Arc::downgrade(&shared));
        shared
    }

    fn lock(&self) -> Result<MutexGuard<'_, Writer>> {
        self.writer
            .lock()
            .map_err(|error| Error::Store(error.to_string()))
    }

    /// The connection, with any open batch committed first, so a write that isn't a chunk (or
    /// one that must be read straight back) lands in order and on its own commit.
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut writer = self.lock()?;
        if let Err(error) = writer.commit() {
            log::warn!("committing streamed chunks: {error}");
        }
        f(&writer.conn)
    }

    /// Runs `f` inside the open batch, opening one if there isn't one. A batch open longer than
    /// the window (the committer fell behind) is committed first.
    pub fn in_batch<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut writer = self.lock()?;
        if writer
            .batch_since
            .is_some_and(|since| since.elapsed() >= BATCH_WINDOW)
        {
            writer.commit()?;
        }
        if writer.batch_since.is_none() {
            writer.conn.execute_batch("BEGIN IMMEDIATE")?;
            writer.batch_since = Some(Instant::now());
            self.opened.notify_one();
        }
        let done = f(&writer.conn);
        // A failure that rolls the transaction back ends the batch with it.
        if writer.conn.is_autocommit() {
            writer.batch_since = None;
        }
        done
    }

    /// Commits the open batch now.
    pub fn commit(&self) -> Result<()> {
        self.lock()?.commit()
    }
}

/// Commits each batch once its window has passed. It holds the store weakly and goes when the
/// store does.
fn start_committer(shared: Weak<Shared>) {
    let spawned = std::thread::Builder::new()
        .name("cormux-store-commit".into())
        .spawn(move || {
            loop {
                let Some(store) = shared.upgrade() else {
                    return;
                };
                let Ok(writer) = store.writer.lock() else {
                    return;
                };
                // Waits for a batch to open; checking now and then for the store to go.
                let (mut writer, _) = match store.opened.wait_timeout_while(
                    writer,
                    Duration::from_secs(1),
                    |writer| writer.batch_since.is_none(),
                ) {
                    Ok(woken) => woken,
                    Err(_) => return,
                };
                let due = writer
                    .batch_since
                    .map(|since| BATCH_WINDOW.saturating_sub(since.elapsed()));
                match due {
                    Some(due) if due.is_zero() => {
                        if let Err(error) = writer.commit() {
                            log::warn!("committing streamed chunks: {error}");
                        }
                    }
                    Some(due) => {
                        drop(writer);
                        drop(store);
                        std::thread::sleep(due);
                    }
                    None => {}
                }
            }
        });
    if let Err(error) = spawned {
        log::warn!("starting the store's committer: {error}");
    }
}
