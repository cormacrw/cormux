//! The store's one writing connection: transcript seqs, and the group commit streamed chunks go
//! through.
//!
//! A streamed chunk (Codex and Antigravity send one per token) used to be a commit of its own:
//! each wrote every page it touched to the WAL again, about 20 KB, and took 50–120 µs. Chunks now
//! go into a batch: the first opens a transaction, the rest join it, and it commits once
//! [`BATCH_WINDOW`] has passed since it opened, or sooner, as soon as anything else is written
//! (any other write commits it first) or something reads the transcript. A chunk still gets its
//! `seq` at once and still streams to the webview at once: only the commit waits.
//!
//! So a seq is seen before its row is saved, and it must never be handed out again, whatever
//! happens to the batch:
//! - Seqs come from a count per thread that only goes up (the rows' own `MAX(seq)` can drop back
//!   when a batch is rolled back), and each thread reserves them [`SEQ_BLOCK`] at a time in
//!   `threads.seq_reserved`, committed and synced before any is handed out. A relaunch numbers
//!   from past the reservation, so a batch a crash lost leaves a gap, never a reused seq.
//!   Closing out lowers each reservation to what was saved, so a clean quit leaves none.
//! - A batch keeps its rows until they commit. A commit that fails, or a chunk whose failure
//!   rolls the transaction back, leaves them to be written again, in the next transaction, under
//!   the same seqs; the failure is logged as an error each time it happens. The one exception
//!   is a row the database refuses outright (its thread was deleted while it waited): it would
//!   be refused forever and hold up every row behind it, so it is dropped, logged.
//! - Once the store is closed out for quitting, nothing is batched: every write commits at once.
//!
//! Every reader takes a gap in the seqs as it comes: they order and page by seq and never count
//! on the next being one more.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension};

use crate::error::{Error, Result};

/// The longest a streamed chunk waits to be committed.
pub const BATCH_WINDOW: Duration = Duration::from_millis(100);

/// Seqs a thread reserves at once. Each reservation is a synced commit, so one every this many
/// rows; a crash leaves at most a gap this big in the thread's seqs.
pub const SEQ_BLOCK: i64 = 256;

const INSERT_EVENT: &str = "INSERT INTO thread_events (thread_id, seq, kind, payload)
     VALUES (?1, ?2, ?3, ?4)";

/// A row in the batch, kept until it commits.
struct Row {
    thread_id: String,
    seq: i64,
    kind: String,
    payload: String,
}

struct Batch {
    /// When it began, or last failed to commit: the committer tries again a window later.
    since: Instant,
    rows: Vec<Row>,
    /// Whether `rows` are written in the connection's open transaction; after a rollback they
    /// aren't, and the next transaction writes them again first.
    written: bool,
}

/// What a thread has handed out: its newest seq, and what it has reserved.
#[derive(Clone, Copy)]
struct ThreadSeq {
    last: i64,
    reserved: i64,
}

pub struct Writer {
    conn: Connection,
    batch: Option<Batch>,
    seqs: HashMap<String, ThreadSeq>,
    /// Closed out for quitting: every write commits at once.
    closed: bool,
    #[cfg(test)]
    fail_next_commit: bool,
    #[cfg(test)]
    abort_next_insert: bool,
}

impl Writer {
    /// Commits the batch, if there is one. On failure its rows stay, to be written again.
    fn commit(&mut self, open: &AtomicBool) -> Result<()> {
        let Some(batch) = &self.batch else {
            return Ok(());
        };
        let committed = if batch.written {
            self.commit_written()
        } else {
            self.write_batch().and_then(|()| self.commit_written())
        };
        match committed {
            Ok(()) => {
                self.batch = None;
                open.store(false, Ordering::Release);
                Ok(())
            }
            Err(error) => {
                if !self.conn.is_autocommit() {
                    let _ = self.conn.execute_batch("ROLLBACK");
                }
                if let Some(batch) = &mut self.batch {
                    batch.written = false;
                    batch.since = Instant::now();
                    log::error!(
                        "committing {} streamed rows failed, trying again: {error}",
                        batch.rows.len()
                    );
                }
                Err(error)
            }
        }
    }

    fn commit_written(&mut self) -> Result<()> {
        #[cfg(test)]
        if std::mem::take(&mut self.fail_next_commit) {
            return Err(Error::Store("commit failed (test)".into()));
        }
        self.conn.execute_batch("COMMIT")?;
        Ok(())
    }

    /// Opens the batch's transaction, writing its rows into it if a rollback took them.
    ///
    /// A row the database refuses outright (a constraint: its thread was deleted while it
    /// waited) would be refused on every try, and every later chunk would wait behind it, so it
    /// is dropped, logged. A refused statement is undone on its own; the rows around it stay.
    fn write_batch(&mut self) -> Result<()> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let Some(batch) = &mut self.batch else {
            return Ok(());
        };
        if !batch.written {
            let mut insert = self.conn.prepare_cached(INSERT_EVENT)?;
            let mut replayed = Vec::with_capacity(batch.rows.len());
            let mut rows = std::mem::take(&mut batch.rows).into_iter();
            while let Some(row) = rows.next() {
                match insert.execute(rusqlite::params![
                    row.thread_id,
                    row.seq,
                    row.kind,
                    row.payload
                ]) {
                    Ok(_) => replayed.push(row),
                    Err(error) if is_constraint(&error) && !self.conn.is_autocommit() => {
                        log::error!(
                            "dropping streamed row {} of thread {}, which can't be saved: {error}",
                            row.seq,
                            row.thread_id
                        );
                    }
                    Err(error) => {
                        // Keep this row and those not yet tried, for the next attempt.
                        replayed.push(row);
                        replayed.extend(rows);
                        batch.rows = replayed;
                        return Err(error.into());
                    }
                }
            }
            batch.rows = replayed;
        }
        batch.written = true;
        Ok(())
    }

    /// The thread's next seq: past every one it has handed out, in this run or, by its
    /// reservation, any run before. A reservation that can't be saved hands out nothing.
    fn next_seq(&mut self, thread_id: &str, open: &AtomicBool) -> Result<i64> {
        let saved: i64 = self
            .conn
            .prepare_cached("SELECT COALESCE(MAX(seq), 0) FROM thread_events WHERE thread_id = ?1")?
            .query_row([thread_id], |row| row.get(0))?;
        let known = match self.seqs.get(thread_id) {
            Some(known) => *known,
            None => {
                let reserved: i64 = self
                    .conn
                    .prepare_cached("SELECT seq_reserved FROM threads WHERE id = ?1")?
                    .query_row([thread_id], |row| row.get(0))
                    .optional()?
                    // No such thread: its row can't be saved either.
                    .unwrap_or(0);
                ThreadSeq {
                    last: reserved,
                    reserved,
                }
            }
        };
        let next = known.last.max(saved) + 1;
        let mut reserved = known.reserved;
        if next > reserved {
            reserved = next + SEQ_BLOCK - 1;
            self.reserve(thread_id, reserved, open)?;
        }
        self.seqs.insert(
            thread_id.to_string(),
            ThreadSeq {
                last: next,
                reserved,
            },
        );
        Ok(next)
    }

    /// Saves the reservation on a commit of its own, synced to disk so a power cut can't take
    /// it back, after committing the batch (its transaction can't hold a commit of its own).
    fn reserve(&mut self, thread_id: &str, reserved: i64, open: &AtomicBool) -> Result<()> {
        if self.batch.as_ref().is_some_and(|batch| batch.written) {
            // On failure the batch's rows wait outside the transaction; the reservation can
            // still be saved.
            let _ = self.commit(open);
        }
        self.conn.pragma_update(None, "synchronous", "FULL")?;
        let saved = self
            .conn
            .prepare_cached("UPDATE threads SET seq_reserved = ?1 WHERE id = ?2")
            .and_then(|mut update| update.execute(rusqlite::params![reserved, thread_id]));
        self.conn.pragma_update(None, "synchronous", "NORMAL")?;
        if saved? == 0 {
            return Err(Error::Store(format!(
                "no thread {thread_id} to reserve seqs for"
            )));
        }
        Ok(())
    }

    /// Saves one transcript row, in the batch if `batched`, and returns its seq.
    fn append(
        &mut self,
        open: &AtomicBool,
        thread_id: &str,
        kind: &str,
        payload: &str,
        batched: bool,
    ) -> Result<i64> {
        let seq = self.next_seq(thread_id, open)?;
        if !batched || self.closed {
            // After the batch, so rows commit in the order they were numbered.
            let _ = self.commit(open);
            self.conn
                .prepare_cached(INSERT_EVENT)?
                .execute(rusqlite::params![thread_id, seq, kind, payload])?;
            return Ok(seq);
        }
        if self
            .batch
            .as_ref()
            .is_some_and(|batch| batch.since.elapsed() >= BATCH_WINDOW)
        {
            let _ = self.commit(open);
        }
        if !self.batch.as_ref().is_some_and(|batch| batch.written) {
            if self.batch.is_none() {
                self.batch = Some(Batch {
                    since: Instant::now(),
                    rows: Vec::new(),
                    written: false,
                });
                open.store(true, Ordering::Release);
            }
            if let Err(error) = self.write_batch() {
                if !self.conn.is_autocommit() {
                    let _ = self.conn.execute_batch("ROLLBACK");
                }
                if let Some(batch) = &mut self.batch {
                    batch.written = false;
                }
                return Err(error);
            }
        }
        let inserted = self.insert_in_batch(thread_id, seq, kind, payload);
        if self.conn.is_autocommit()
            && let Some(batch) = &mut self.batch
        {
            // The failure rolled the transaction back, rows before this one with it.
            batch.written = false;
        }
        inserted?;
        if let Some(batch) = &mut self.batch {
            batch.rows.push(Row {
                thread_id: thread_id.to_string(),
                seq,
                kind: kind.to_string(),
                payload: payload.to_string(),
            });
        }
        Ok(seq)
    }

    fn insert_in_batch(
        &mut self,
        thread_id: &str,
        seq: i64,
        kind: &str,
        payload: &str,
    ) -> Result<()> {
        #[cfg(test)]
        if std::mem::take(&mut self.abort_next_insert) {
            self.conn.execute_batch("ROLLBACK")?;
            return Err(Error::Store("insert aborted the transaction (test)".into()));
        }
        self.conn
            .prepare_cached(INSERT_EVENT)?
            .execute(rusqlite::params![thread_id, seq, kind, payload])?;
        Ok(())
    }

    /// Commits the batch, lowers each thread's reservation to what it saved, and commits every
    /// write from now on at once.
    fn close_out(&mut self, open: &AtomicBool) -> Result<()> {
        self.closed = true;
        self.commit(open)?;
        let seqs: Vec<(String, i64)> = self
            .seqs
            .iter()
            .map(|(thread_id, seq)| (thread_id.clone(), seq.last))
            .collect();
        for (thread_id, last) in seqs {
            self.conn
                .prepare_cached("UPDATE threads SET seq_reserved = ?1 WHERE id = ?2")?
                .execute(rusqlite::params![last, thread_id])?;
            if let Some(seq) = self.seqs.get_mut(&thread_id) {
                seq.reserved = last;
            }
        }
        Ok(())
    }
}

pub struct Shared {
    writer: Mutex<Writer>,
    /// Told when a batch opens, so the committer knows when to wake.
    opened: Condvar,
    /// Whether a batch is waiting, so a read with nothing to commit needn't take the lock.
    open: AtomicBool,
}

impl Drop for Shared {
    fn drop(&mut self) {
        if let Ok(writer) = self.writer.get_mut()
            && let Err(error) = writer.commit(&self.open)
        {
            log::error!("committing the last streamed chunks: {error}");
        }
    }
}

impl Shared {
    pub fn new(conn: Connection) -> Arc<Self> {
        let shared = Arc::new(Self {
            writer: Mutex::new(Writer {
                conn,
                batch: None,
                seqs: HashMap::new(),
                closed: false,
                #[cfg(test)]
                fail_next_commit: false,
                #[cfg(test)]
                abort_next_insert: false,
            }),
            opened: Condvar::new(),
            open: AtomicBool::new(false),
        });
        start_committer(Arc::downgrade(&shared));
        shared
    }

    fn lock(&self) -> Result<MutexGuard<'_, Writer>> {
        self.writer
            .lock()
            .map_err(|error| Error::Store(error.to_string()))
    }

    /// The connection, with the batch committed first, so a write that isn't a chunk lands
    /// after the chunks numbered before it. A batch that fails to commit (logged) waits to be
    /// written again; the write goes ahead.
    pub fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut writer = self.lock()?;
        let _ = writer.commit(&self.open);
        f(&writer.conn)
    }

    /// Saves a transcript row and returns its seq: a streamed chunk (`batched`) joins the batch,
    /// anything else commits at once.
    pub fn append(&self, thread_id: &str, kind: &str, payload: &str, batched: bool) -> Result<i64> {
        let mut writer = self.lock()?;
        let opened = writer.batch.is_none();
        let seq = writer.append(&self.open, thread_id, kind, payload, batched)?;
        if opened && writer.batch.is_some() {
            self.opened.notify_one();
        }
        Ok(seq)
    }

    /// Commits the batch now, so a read sees it. With none waiting it takes no lock.
    pub fn commit(&self) -> Result<()> {
        if !self.open.load(Ordering::Acquire) {
            return Ok(());
        }
        self.lock()?.commit(&self.open)
    }

    /// For quitting: see [`Writer::close_out`].
    pub fn close_out(&self) -> Result<()> {
        self.lock()?.close_out(&self.open)
    }

    /// The next commit fails, rolling its batch back.
    #[cfg(test)]
    pub fn fail_next_commit(&self) {
        self.lock().unwrap().fail_next_commit = true;
    }

    /// The next chunk fails with an error that rolls the open batch back.
    #[cfg(test)]
    pub fn abort_next_insert(&self) {
        self.lock().unwrap().abort_next_insert = true;
    }

    /// Writes go unchecked against their foreign keys, so a test can reach what they'd catch.
    #[cfg(test)]
    pub fn without_foreign_keys(&self) {
        let writer = self.lock().unwrap();
        writer
            .conn
            .pragma_update(None, "foreign_keys", false)
            .unwrap();
    }

    /// What a crash does: the batch is gone uncommitted, and so is everything in memory.
    #[cfg(test)]
    pub fn lose_batch(&self) {
        let mut writer = self.lock().unwrap();
        if writer.batch.take().is_some_and(|batch| batch.written) {
            writer.conn.execute_batch("ROLLBACK").unwrap();
        }
        writer.seqs.clear();
        self.open.store(false, Ordering::Release);
    }
}

fn is_constraint(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::ConstraintViolation)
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
                // Waits for a batch to open, checking now and then for the store to go.
                let (mut writer, _) = match store.opened.wait_timeout_while(
                    writer,
                    Duration::from_secs(1),
                    |writer| writer.batch.is_none(),
                ) {
                    Ok(woken) => woken,
                    Err(_) => return,
                };
                let due = writer
                    .batch
                    .as_ref()
                    .map(|batch| BATCH_WINDOW.saturating_sub(batch.since.elapsed()));
                match due {
                    // A failure is logged, and its batch tried again a window later.
                    Some(due) if due.is_zero() => {
                        let _ = writer.commit(&store.open);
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
