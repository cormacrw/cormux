//! The `thread_events` table, which only the transcript writes and reads.

use std::sync::LazyLock;

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::Result;
use crate::store::{Store, query_all, query_rows};

use super::{EXIT, MESSAGE, TOOL, TURN_END};

const THREAD_EVENT_PAGE: u32 = 2_000;
const THREAD_EVENT_PAGE_MAX: u32 = 10_000;

#[derive(Debug, Clone)]
pub struct ThreadEventRow {
    pub seq: i64,
    pub kind: String,
    pub payload: String,
    /// When it was saved, in Unix milliseconds (0 if the stored time can't be read).
    pub at_ms: i64,
}

/// A window of a thread's rows, oldest first.
#[derive(Debug, Clone)]
pub struct ThreadEventPage {
    pub events: Vec<ThreadEventRow>,
    pub has_older: bool,
    pub has_newer: bool,
}

/// `created_at` (SQLite `datetime('now')`, UTC to the second) as Unix milliseconds.
const AT_MS: &str = "COALESCE(CAST(strftime('%s', created_at) AS INTEGER) * 1000, 0)";

/// The last message from the user or end of a turn. Streamed output doesn't count, so a working
/// thread holds its place in the sidebar.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadActivityRow {
    pub thread_id: String,
    /// Unix milliseconds.
    pub at_ms: i64,
}

/// What the row-rewriting migration does with one transcript row.
pub enum Rewrite {
    Keep,
    Replace { kind: String, payload: String },
    Delete,
}

/// Rewrites every transcript row, thread by thread in order, and every approval payload.
pub(super) fn rewrite_rows(
    conn: &Connection,
    mut event: impl FnMut(&str, i64, &str, &str) -> Rewrite,
    mut approval: impl FnMut(&str) -> Option<String>,
) -> Result<()> {
    let rows = {
        let mut stmt = conn.prepare(
            "SELECT id, thread_id, seq, kind, payload FROM thread_events
             ORDER BY thread_id, seq",
        )?;
        stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, thread_id, seq, kind, payload) in rows {
        match event(&thread_id, seq, &kind, &payload) {
            Rewrite::Keep => {}
            Rewrite::Replace { kind, payload } => {
                conn.execute(
                    "UPDATE thread_events SET kind = ?1, payload = ?2 WHERE id = ?3",
                    rusqlite::params![kind, payload, id],
                )?;
            }
            Rewrite::Delete => {
                conn.execute("DELETE FROM thread_events WHERE id = ?1", [id])?;
            }
        }
    }
    let approvals = {
        let mut stmt = conn.prepare("SELECT id, payload FROM approvals")?;
        stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    for (id, payload) in approvals {
        if let Some(payload) = approval(&payload) {
            conn.execute(
                "UPDATE approvals SET payload = ?1 WHERE id = ?2",
                rusqlite::params![payload, id],
            )?;
        }
    }
    Ok(())
}

/// When each visible thread last moved: its newest turn end, engine exit or user message.
/// Threads that never have are left out. The row condition must stay word for word what the
/// `thread_events_activity` partial index (migration 020) declares, or SQLite walks every
/// streamed chunk of a thread mid-turn.
static ACTIVITY_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT thread_id,
        {AT_MS} FROM (
        SELECT t.id AS thread_id, (
            SELECT e.created_at FROM thread_events e
            WHERE e.thread_id = t.id
              AND (e.kind IN ('{TURN_END}', '{EXIT}')
                   OR (e.kind = '{MESSAGE}' AND json_extract(e.payload, '$.role') = 'user'))
            ORDER BY e.seq DESC LIMIT 1
        ) AS created_at
        FROM visible_threads t
     ) WHERE created_at IS NOT NULL"
    )
});

/// A thread's session steps. The row condition must stay word for word what the
/// `thread_events_session_steps` partial index declares, or SQLite reads every tool row of the
/// thread to find them.
static SESSION_STEPS_SQL: LazyLock<String> = LazyLock::new(|| {
    let kinds = super::CONVERSATION_STEP_KINDS
        .map(|kind| format!("'{kind}'"))
        .join(", ");
    format!(
        "SELECT seq, payload FROM thread_events
         WHERE thread_id = ?1 AND kind = '{TOOL}'
           AND CASE WHEN json_valid(payload) THEN json_extract(payload, '$.step.kind') END
               IN ({kinds})
         ORDER BY seq"
    )
});

/// The thread's messages whose role is the user's, through `thread_events_messages`. Only a
/// user's message reads as one, so this holds every row that does, and maybe a few more.
static USER_MESSAGES_SQL: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT seq, {AT_MS}, payload FROM thread_events
         WHERE thread_id = ?1 AND kind = '{MESSAGE}'
           AND CASE WHEN json_valid(payload) THEN json_extract(payload, '$.role') END = 'user'
         ORDER BY seq"
    )
});

pub(crate) fn activity_in(conn: &Connection) -> Result<Vec<ThreadActivityRow>> {
    query_all(conn, &ACTIVITY_SQL, |row| {
        Ok(ThreadActivityRow {
            thread_id: row.get(0)?,
            at_ms: row.get(1)?,
        })
    })
}

impl Store {
    /// How SQLite runs the activity lookup, for checking it uses its index.
    #[cfg(test)]
    pub fn activity_query_plan(&self) -> Result<String> {
        self.with_read(|conn| {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {}", *ACTIVITY_SQL))?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(3))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.join("\n"))
        })
    }

    pub fn thread_event_page(
        &self,
        thread_id: &str,
        after_seq: Option<i64>,
        before_seq: Option<i64>,
        limit: Option<u32>,
    ) -> Result<ThreadEventPage> {
        self.commit_batch()?;
        let limit = limit
            .unwrap_or(THREAD_EVENT_PAGE)
            .clamp(1, THREAD_EVENT_PAGE_MAX) as i64;
        self.with_read(|conn| {
            let mut events = if let Some(after) = after_seq {
                let sql = format!(
                    "SELECT seq, kind, payload, {AT_MS} FROM thread_events
                     WHERE thread_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3"
                );
                let params = rusqlite::params![thread_id, after, limit];
                query_rows(conn, &sql, params, row_to_event)?
            } else {
                let sql = format!(
                    "SELECT seq, kind, payload, {AT_MS} FROM thread_events
                     WHERE thread_id = ?1 AND seq < ?2 ORDER BY seq DESC LIMIT ?3"
                );
                let before = before_seq.unwrap_or(i64::MAX);
                let params = rusqlite::params![thread_id, before, limit];
                query_rows(conn, &sql, params, row_to_event)?
            };
            events.sort_by_key(|row| row.seq);
            let exists = |condition: &str, seq: i64| -> Result<bool> {
                Ok(conn
                    .prepare_cached(&format!(
                        "SELECT EXISTS (
                            SELECT 1 FROM thread_events WHERE thread_id = ?1 AND seq {condition} ?2
                         )"
                    ))?
                    .query_row(rusqlite::params![thread_id, seq], |row| row.get(0))?)
            };
            let has_older = match events.first() {
                Some(first) => exists("<", first.seq)?,
                None => false,
            };
            let has_newer = match events.last() {
                Some(last) => exists(">", last.seq)?,
                None => false,
            };
            Ok(ThreadEventPage {
                events,
                has_older,
                has_newer,
            })
        })
    }

    /// How SQLite finds a thread's session steps, for checking it uses its index.
    #[cfg(test)]
    pub fn session_steps_query_plan(&self) -> Result<String> {
        self.with_read(|conn| {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {}", *SESSION_STEPS_SQL))?;
            let rows = stmt.query_map(["t1"], |row| row.get::<_, String>(3))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.join("\n"))
        })
    }

    /// The thread's session steps as `(seq, payload)`, oldest first.
    pub fn session_steps(&self, thread_id: &str) -> Result<Vec<(i64, String)>> {
        self.commit_batch()?;
        self.with_read(|conn| {
            query_rows(conn, &SESSION_STEPS_SQL, [thread_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
        })
    }

    /// The rows a thread's conversation summaries depend on, oldest first, as `(seq, at_ms,
    /// payload if it is a message)`: the first and last row between each pair of `boundaries`
    /// (the session steps' seqs, oldest first) and every message from the user. A summary only
    /// reads where each conversation starts and last moved, and what you asked in it, so these
    /// summarise the same as every row does, without reading a long thread end to end.
    pub fn conversation_rows(
        &self,
        thread_id: &str,
        boundaries: &[i64],
    ) -> Result<Vec<(i64, i64, Option<String>)>> {
        self.commit_batch()?;
        self.with_read(|conn| {
            let mut rows: Vec<(i64, i64, Option<String>)> =
                query_rows(conn, &USER_MESSAGES_SQL, [thread_id], |row| {
                    Ok((row.get(0)?, row.get(1)?, Some(row.get(2)?)))
                })?;
            let mut ends = conn.prepare_cached(
                "SELECT MIN(seq), MAX(seq) FROM thread_events
                 WHERE thread_id = ?1 AND seq > ?2 AND seq < ?3",
            )?;
            let mut at = conn.prepare_cached(&format!(
                "SELECT {AT_MS} FROM thread_events WHERE thread_id = ?1 AND seq = ?2"
            ))?;
            let starts = std::iter::once(0).chain(boundaries.iter().copied());
            let stops = boundaries.iter().copied().chain(std::iter::once(i64::MAX));
            for (after, before) in starts.zip(stops) {
                let (first, last): (Option<i64>, Option<i64>) = ends
                    .query_row(rusqlite::params![thread_id, after, before], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })?;
                for seq in first.into_iter().chain(last) {
                    let at_ms =
                        at.query_row(rusqlite::params![thread_id, seq], |row| row.get(0))?;
                    rows.push((seq, at_ms, None));
                }
            }
            // A user message that is also a stretch's end is kept once, with its text.
            rows.sort_by_key(|(seq, _, payload)| (*seq, payload.is_none()));
            rows.dedup_by_key(|(seq, ..)| *seq);
            Ok(rows)
        })
    }

    /// Every row of the thread as `(seq, at_ms, payload if it is a message)`, oldest first:
    /// what `conversation_rows` stands in for, which tests hold it to.
    #[cfg(test)]
    pub fn message_rows(&self, thread_id: &str) -> Result<Vec<(i64, i64, Option<String>)>> {
        self.with_read(|conn| {
            query_rows(
                conn,
                &format!(
                    "SELECT seq, {AT_MS}, CASE WHEN kind = '{MESSAGE}' THEN payload END
                 FROM thread_events WHERE thread_id = ?1 ORDER BY seq"
                ),
                [thread_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
        })
    }

    /// The newest `seq` among the thread's rows of `kind`, or 0 if it has none.
    pub fn last_seq_of_kind(&self, thread_id: &str, kind: &'static str) -> Result<i64> {
        self.commit_batch()?;
        self.with_read(|conn| {
            Ok(conn
                .prepare_cached(&format!(
                    "SELECT COALESCE(MAX(seq), 0) FROM thread_events
                     WHERE thread_id = ?1 AND kind = {}",
                    kind_literal(kind)
                ))?
                .query_row([thread_id], |row| row.get(0))?)
        })
    }

    /// Hands the thread's rows (only those of `kind`, if given) to `visit` as `(seq, kind,
    /// payload)`, oldest or newest first, until it returns false.
    pub fn visit_events(
        &self,
        thread_id: &str,
        kind: Option<&'static str>,
        newest_first: bool,
        mut visit: impl FnMut(i64, &str, &str) -> bool,
    ) -> Result<()> {
        self.commit_batch()?;
        let sql = visit_sql(kind, newest_first);
        self.with_read(|conn| {
            let mut stmt = conn.prepare_cached(&sql)?;
            let mut rows = stmt.query([thread_id])?;
            while let Some(row) = rows.next()? {
                let seq: i64 = row.get(0)?;
                let kind: String = row.get(1)?;
                let payload: String = row.get(2)?;
                if !visit(seq, &kind, &payload) {
                    break;
                }
            }
            Ok(())
        })
    }

    /// A page of the transcript after `since`, oldest first, as `(seq, kind, payload)`.
    pub fn thread_events_after(
        &self,
        thread_id: &str,
        since: i64,
        limit: i64,
    ) -> Result<Vec<(i64, String, String)>> {
        self.commit_batch()?;
        self.with_read(|conn| {
            query_rows(
                conn,
                "SELECT seq, kind, payload FROM thread_events
                 WHERE thread_id = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
                rusqlite::params![thread_id, since, limit],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
        })
    }

    /// Saves a row on a commit of its own. The store's writer numbers it (see `store::writer`):
    /// past every seq the thread has handed out, so none is ever reused.
    pub fn append_event(&self, thread_id: &str, kind: &str, payload: &str) -> Result<i64> {
        self.append_row(thread_id, kind, payload, false)
    }

    /// `append_event` for a streamed chunk, which joins the open batch of them instead of
    /// committing on its own (see `store::writer`). Its `seq` is never handed out again.
    pub fn append_chunk(&self, thread_id: &str, kind: &str, payload: &str) -> Result<i64> {
        self.append_row(thread_id, kind, payload, true)
    }
}

/// `kind` as a SQL literal. The kind is written into the statement rather than bound because
/// SQLite only uses a partial index (`thread_events_messages`, migration 019) when the query
/// names the index's condition literally; bound, it walks every row of the thread. Only the
/// transcript's own kind constants come here, and they are checked to be plain words.
fn kind_literal(kind: &'static str) -> String {
    assert!(
        !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
        "not a transcript kind: {kind}"
    );
    format!("'{kind}'")
}

fn visit_sql(kind: Option<&'static str>, newest_first: bool) -> String {
    let order = if newest_first { "DESC" } else { "ASC" };
    let only = kind
        .map(|kind| format!(" AND kind = {}", kind_literal(kind)))
        .unwrap_or_default();
    format!(
        "SELECT seq, kind, payload FROM thread_events
         WHERE thread_id = ?1{only} ORDER BY seq {order}"
    )
}

fn row_to_event(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadEventRow> {
    Ok(ThreadEventRow {
        seq: row.get(0)?,
        kind: row.get(1)?,
        payload: row.get(2)?,
        at_ms: row.get(3)?,
    })
}

#[cfg(test)]
mod tests {
    use crate::model::{ThreadStatus, WorkspaceLifecycle};
    use crate::store::Store;

    use super::ThreadEventPage;

    #[test]
    fn transcripts_page_from_the_newest_rows() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        for index in 0..5 {
            store
                .append_event("t1", "tool", &format!("{{\"n\":{index}}}"))
                .unwrap();
        }
        let seqs =
            |page: &ThreadEventPage| page.events.iter().map(|row| row.seq).collect::<Vec<_>>();

        let newest = store.thread_event_page("t1", None, None, Some(2)).unwrap();
        assert_eq!(seqs(&newest), vec![4, 5]);
        assert!(newest.has_older);

        let older = store
            .thread_event_page("t1", None, Some(4), Some(10))
            .unwrap();
        assert_eq!(seqs(&older), vec![1, 2, 3]);
        assert!(!older.has_older);

        assert!(older.has_newer);

        let catch_up = store.thread_event_page("t1", Some(3), None, None).unwrap();
        assert_eq!(seqs(&catch_up), vec![4, 5]);
        assert!(!catch_up.has_newer);
        assert!(
            catch_up.events[0].at_ms > 1_700_000_000_000,
            "stored time in ms"
        );

        let empty = store.thread_event_page("gone", None, None, None).unwrap();
        assert!(empty.events.is_empty() && !empty.has_older);
    }

    /// `CORMUX_BENCH_DB=/path/to/a/copy.db cargo test --release --lib append_timing -- --ignored
    /// --nocapture`: what saving a streamed chunk costs, on a copy of a real database (it is
    /// written to) or, without the variable, a fresh one.
    #[test]
    #[ignore = "benchmark; prints timings"]
    fn append_timing() {
        use std::time::Instant;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bench.db");
        if let Ok(source) = std::env::var("CORMUX_BENCH_DB") {
            std::fs::copy(source, &path).unwrap();
        }
        let store = Store::open(&path, &[]).unwrap();
        let thread: String = store
            .with_read(|conn| {
                Ok(conn
                    .query_row(
                        "SELECT thread_id FROM thread_events GROUP BY thread_id
                         ORDER BY COUNT(*) DESC LIMIT 1",
                        [],
                        |row| row.get(0),
                    )
                    .ok())
            })
            .unwrap()
            .unwrap_or_else(|| {
                store.seed_workspace("w1", WorkspaceLifecycle::Idle);
                store.seed_thread("t1", "w1", ThreadStatus::Idle);
                "t1".into()
            });
        let chunk = r#"{"type":"messageChunk","role":"agent","text":"a streamed token"}"#;
        let wal = || std::fs::metadata(path.with_extension("db-wal")).map_or(0, |m| m.len());
        const N: u32 = 5_000;
        let before = wal();
        let start = Instant::now();
        for _ in 0..N {
            if std::env::var("CORMUX_BENCH_UNBATCHED").is_ok() {
                store.append_event(&thread, "message", chunk).unwrap();
            } else {
                store.append_chunk(&thread, "message", chunk).unwrap();
            }
        }
        store.commit_batch().unwrap();
        let took = start.elapsed();
        eprintln!(
            "{N} chunk appends: {:?} ({:.1} us each), WAL grew {} KB",
            took,
            took.as_secs_f64() * 1e6 / f64::from(N),
            (wal() - before) / 1024
        );
        let checkpoint: (i64, i64, i64) = store
            .with_conn(|conn| {
                Ok(conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?)
            })
            .unwrap();
        eprintln!("checkpoint (busy, wal pages, checkpointed): {checkpoint:?}");
    }

    fn plan(store: &Store, sql: &str) -> String {
        store
            .with_read(|conn| {
                let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
                let rows = stmt.query_map(["t1"], |row| row.get::<_, String>(3))?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.join("\n"))
            })
            .unwrap()
    }

    /// Bug: the kind was bound as a parameter, which SQLite can't match against the partial
    /// index's `WHERE kind = 'message'`, so reading a thread's messages walked all its rows.
    #[test]
    fn reading_a_threads_messages_uses_the_message_index() {
        let store = Store::in_memory().unwrap();
        for newest_first in [true, false] {
            let sql = super::visit_sql(Some(super::MESSAGE), newest_first);
            let plan = plan(&store, &sql);
            assert!(plan.contains("thread_events_messages"), "{plan}");
        }
        let plan = plan(
            &store,
            &format!(
                "SELECT COALESCE(MAX(seq), 0) FROM thread_events WHERE thread_id = ?1 AND kind = {}",
                super::kind_literal(super::MESSAGE)
            ),
        );
        assert!(plan.contains("thread_events_messages"), "{plan}");
    }

    #[test]
    #[should_panic(expected = "not a transcript kind")]
    fn a_kind_that_isnt_a_plain_word_is_refused() {
        super::kind_literal("x' OR '1'='1");
    }

    /// Bug: the append's `INSERT … RETURNING` was read with `query_row`, which resets the
    /// statement after its row instead of stepping it to the end. SQLite only runs the WAL's
    /// autocheckpoint from a step that finishes, so no append ever checkpointed and the WAL grew
    /// by every page every append wrote (79 MB was seen).
    #[test]
    fn appending_lets_the_wal_checkpoint() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        let store = Store::open(&path, &[]).unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        let chunk = format!(
            r#"{{"type":"messageChunk","role":"agent","text":"{}"}}"#,
            "x".repeat(200)
        );
        for _ in 0..3_000 {
            store.append_event("t1", "message", &chunk).unwrap();
        }
        let wal = std::fs::metadata(path.with_extension("db-wal"))
            .unwrap()
            .len();
        assert!(wal < 8 * 1024 * 1024, "the WAL grew to {} KB", wal / 1024);
    }

    fn committed_rows(path: &std::path::Path) -> i64 {
        rusqlite::Connection::open(path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM thread_events", [], |row| row.get(0))
            .unwrap()
    }

    /// Streamed chunks commit in batches; what reads the transcript, and every other write,
    /// commits them first, and the rest are committed within the window.
    #[test]
    fn chunks_commit_in_batches_that_reads_and_other_writes_see() {
        use crate::store::writer::BATCH_WINDOW;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        let store = Store::open(&path, &[]).unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);

        let seqs: Vec<i64> = (0..3)
            .map(|_| store.append_chunk("t1", "message", "{}").unwrap())
            .collect();
        assert_eq!(seqs, [1, 2, 3], "each chunk has its seq at once");
        assert_eq!(committed_rows(&path), 0, "not committed yet");
        let page = store.thread_event_page("t1", None, None, None).unwrap();
        assert_eq!(page.events.len(), 3, "a read sees them");
        assert_eq!(committed_rows(&path), 3);

        store.append_chunk("t1", "message", "{}").unwrap();
        assert_eq!(store.append_event("t1", "turn_end", "{}").unwrap(), 5);
        assert_eq!(
            committed_rows(&path),
            5,
            "another write commits the batch first"
        );

        store.append_chunk("t1", "message", "{}").unwrap();
        std::thread::sleep(BATCH_WINDOW * 4);
        assert_eq!(
            committed_rows(&path),
            6,
            "the window's batch commits by itself"
        );

        store.append_chunk("t1", "message", "{}").unwrap();
        drop(store);
        assert_eq!(
            committed_rows(&path),
            7,
            "closing the store commits the last batch"
        );
    }

    fn file_store() -> (tempfile::TempDir, std::path::PathBuf, Store) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        let store = Store::open(&path, &[]).unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        (dir, path, store)
    }

    fn saved_seqs(store: &Store) -> Vec<i64> {
        let page = store.thread_event_page("t1", None, None, None).unwrap();
        page.events.iter().map(|row| row.seq).collect()
    }

    /// Bug: a batch whose commit failed was dropped, and its seqs (already streamed to the
    /// webview and the phone) were handed out again to the rows after it.
    #[test]
    fn a_failed_commit_never_hands_a_seq_out_again_or_loses_its_chunks() {
        let (_dir, _path, store) = file_store();
        let streamed: Vec<i64> = (0..3)
            .map(|_| store.append_chunk("t1", "message", "{}").unwrap())
            .collect();
        store.writer().fail_next_commit();
        let turn_end = store.append_event("t1", "turn_end", "{}").unwrap();
        assert!(turn_end > 3, "seq {turn_end} was already streamed");
        let later = store.append_chunk("t1", "message", "{}").unwrap();
        assert!(later > turn_end);
        store.commit_batch().unwrap();
        let saved = saved_seqs(&store);
        assert_eq!(saved, [streamed, vec![turn_end, later]].concat());
    }

    /// Bug: a chunk failing with an error that rolls the transaction back took the chunks
    /// saved before it in the same batch with it, though each had returned `Ok`.
    #[test]
    fn a_chunk_that_aborts_the_batch_keeps_the_chunks_before_it() {
        let (_dir, _path, store) = file_store();
        let first = store.append_chunk("t1", "message", "{}").unwrap();
        let second = store.append_chunk("t1", "message", "{}").unwrap();
        store.writer().abort_next_insert();
        assert!(store.append_chunk("t1", "message", "{}").is_err());
        let after = store.append_chunk("t1", "message", "{}").unwrap();
        assert!(after > second);
        store.commit_batch().unwrap();
        assert_eq!(saved_seqs(&store), [first, second, after]);
    }

    /// Bug: after a crash lost the open batch, the relaunched app numbered from the last saved
    /// row, reusing seqs the phone had already seen, so its catch-up read (everything after
    /// the newest seq it saw) skipped the rows saved under them.
    #[test]
    fn seqs_seen_before_a_crash_are_not_reused_after_it() {
        let (_dir, path, store) = file_store();
        let saved = store.append_event("t1", "message", "{}").unwrap();
        let newest_seen = (0..3)
            .map(|_| store.append_chunk("t1", "message", "{}").unwrap())
            .max()
            .unwrap();
        store.writer().lose_batch();
        drop(store);

        let store = Store::open(&path, &[]).unwrap();
        let next = store.append_event("t1", "turn_end", "{}").unwrap();
        assert!(
            next > newest_seen,
            "seq {next} was streamed before the crash"
        );
        let caught_up = store.thread_events_after("t1", newest_seen, 100).unwrap();
        assert_eq!(
            caught_up.iter().map(|(seq, ..)| *seq).collect::<Vec<_>>(),
            [next]
        );
        assert_eq!(saved_seqs(&store), [saved, next]);
    }

    /// Bug: after two failed commits, deleting the repo took the thread whose chunks were
    /// waiting to be written again. They failed its foreign key on every replay, so every later
    /// chunk, for every thread, and every transcript read failed until a restart.
    #[test]
    fn chunks_whose_thread_was_deleted_dont_wedge_the_store() {
        use crate::store::fixtures::{repo, workspace};
        let (_dir, _path, store) = file_store();
        store.upsert_repo(&repo("r2")).unwrap();
        let mut other = workspace("w2", WorkspaceLifecycle::Idle);
        other.repo_id = "r2".into();
        store.insert_workspace(&other).unwrap();
        store.seed_thread("t2", "w2", ThreadStatus::Idle);

        store.append_chunk("t1", "message", "{}").unwrap();
        let waiting = store.append_chunk("t2", "message", "{}").unwrap();
        store.writer().fail_next_commit();
        assert!(store.commit_batch().is_err());
        store.writer().fail_next_commit();
        store.delete_repo("r1").unwrap();

        let seq = store.append_chunk("t2", "message", "{}").unwrap();
        store.commit_batch().unwrap();
        let page = store.thread_event_page("t2", None, None, None).unwrap();
        assert_eq!(
            page.events.iter().map(|row| row.seq).collect::<Vec<_>>(),
            [waiting, seq]
        );
        assert!(
            store
                .thread_event_page("t1", None, None, None)
                .unwrap()
                .events
                .is_empty()
        );
    }

    /// A reservation that saves nothing (no such thread) must not hand out seqs it never
    /// recorded.
    #[test]
    fn a_reservation_that_saves_nothing_hands_out_no_seq() {
        let (_dir, _path, store) = file_store();
        store.writer().without_foreign_keys();
        assert!(store.append_event("gone", "message", "{}").is_err());
        assert!(store.append_chunk("gone", "message", "{}").is_err());
    }

    /// Quitting closes the store out while engines told to stop may still be writing: nothing
    /// after that waits in a batch the exiting process would never commit.
    #[test]
    fn chunks_saved_after_closing_out_are_committed_at_once() {
        let (_dir, path, store) = file_store();
        store.close_out().unwrap();
        store.append_chunk("t1", "message", "{}").unwrap();
        assert_eq!(committed_rows(&path), 1);
    }

    /// Seqs are reserved a block at a time; a clean quit gives back what wasn't used, so only a
    /// crash leaves a gap, and never one bigger than a block.
    #[test]
    fn a_clean_quit_leaves_no_gap_and_a_crash_at_most_a_block() {
        use crate::store::writer::SEQ_BLOCK;
        let (_dir, path, store) = file_store();
        store.append_chunk("t1", "message", "{}").unwrap();
        store.close_out().unwrap();
        drop(store);
        let store = Store::open(&path, &[]).unwrap();
        assert_eq!(store.append_event("t1", "turn_end", "{}").unwrap(), 2);
        store.writer().lose_batch();
        drop(store);
        let store = Store::open(&path, &[]).unwrap();
        let after_crash = store.append_event("t1", "turn_end", "{}").unwrap();
        assert!(
            after_crash > 2 && after_crash <= 2 + SEQ_BLOCK,
            "{after_crash}"
        );
    }

    /// Bug: every transcript read took the writer's lock to commit a batch, even with none
    /// open, so a page read queued behind any long write.
    #[test]
    fn a_read_with_no_batch_open_doesnt_wait_for_the_writer() {
        let (_dir, _path, store) = file_store();
        store.append_event("t1", "message", "{}").unwrap();
        let (held, hold) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let writer = store.clone();
        let writing = std::thread::spawn(move || {
            writer
                .with_conn(|_| {
                    held.send(()).unwrap();
                    released.recv().unwrap();
                    Ok(())
                })
                .unwrap();
        });
        hold.recv().unwrap();
        let (read, answer) = std::sync::mpsc::channel();
        let reader = store.clone();
        std::thread::spawn(move || read.send(saved_seqs(&reader)).unwrap());
        let got = answer.recv_timeout(std::time::Duration::from_secs(2));
        release.send(()).unwrap();
        writing.join().unwrap();
        assert_eq!(got, Ok(vec![1]), "the read waited on the write");
    }

    #[test]
    fn a_chunk_that_fails_to_save_leaves_the_batch_usable() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        store.append_chunk("t1", "message", "{}").unwrap();
        assert!(
            store
                .append_chunk("no-such-thread", "message", "{}")
                .is_err()
        );
        assert_eq!(store.append_chunk("t1", "message", "{}").unwrap(), 2);
        let page = store.thread_event_page("t1", None, None, None).unwrap();
        assert_eq!(page.events.len(), 2);
    }

    #[test]
    fn appended_events_number_from_one_per_thread() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        for id in ["a", "b"] {
            store.seed_thread(id, "w1", ThreadStatus::Idle);
        }
        assert_eq!(store.append_event("a", "tool", "{}").unwrap(), 1);
        assert_eq!(store.append_event("a", "tool", "{}").unwrap(), 2);
        assert_eq!(store.append_event("b", "tool", "{}").unwrap(), 1);
        assert_eq!(store.append_event("a", "tool", "{}").unwrap(), 3);
        assert_eq!(store.last_seq_of_kind("a", "message").unwrap(), 0);
        assert_eq!(store.last_seq_of_kind("a", "tool").unwrap(), 3);
    }
}
