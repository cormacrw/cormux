//! `scheduled`: the timers and watches threads' agents set, until each is delivered or cancelled.

use rusqlite::{Connection, OptionalExtension, params};

use super::{Fired, ScheduledKind, ScheduledRow, WatchUntil};
use crate::error::Result;
use crate::store::{Store, query_all};

const COLUMNS: &str = "id, thread_id, kind, note, due_at_ms, command, every_secs, until_condition,
     expires_at_ms, checks, last_checked_at_ms, last_exit, baseline_output, last_output, fired,
     created_at_ms";

/// Rows whose thread is in a live workspace; a torn-down thread's are left for `drop_dead`.
const LIVE: &str = "thread_id IN (
         SELECT id FROM threads WHERE workspace_id IN (SELECT id FROM live_workspaces)
     )";

fn row_at(row: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduledRow> {
    Ok(ScheduledRow {
        id: row.get(0)?,
        thread_id: row.get(1)?,
        kind: ScheduledKind::parse(&row.get::<_, String>(2)?),
        note: row.get(3)?,
        due_at_ms: row.get(4)?,
        command: row.get(5)?,
        every_secs: row.get(6)?,
        until: row
            .get::<_, Option<String>>(7)?
            .as_deref()
            .map(WatchUntil::parse),
        expires_at_ms: row.get(8)?,
        checks: row.get(9)?,
        last_checked_at_ms: row.get(10)?,
        last_exit: row.get(11)?,
        baseline_output: row.get(12)?,
        last_output: row.get(13)?,
        fired: row
            .get::<_, Option<String>>(14)?
            .as_deref()
            .map(Fired::parse),
        created_at_ms: row.get(15)?,
    })
}

/// The live threads' scheduled rows, soonest first, for the snapshot and the scheduler.
pub(crate) fn live_in(conn: &Connection) -> Result<Vec<ScheduledRow>> {
    query_all(
        conn,
        &format!("SELECT {COLUMNS} FROM scheduled WHERE {LIVE} ORDER BY due_at_ms, rowid"),
        row_at,
    )
}

impl Store {
    pub fn insert_scheduled(&self, row: &ScheduledRow) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                &format!(
                    "INSERT INTO scheduled ({COLUMNS})
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)"
                ),
                params![
                    row.id,
                    row.thread_id,
                    row.kind.as_str(),
                    row.note,
                    row.due_at_ms,
                    row.command,
                    row.every_secs,
                    row.until.map(WatchUntil::as_str),
                    row.expires_at_ms,
                    row.checks,
                    row.last_checked_at_ms,
                    row.last_exit,
                    row.baseline_output,
                    row.last_output,
                    row.fired.map(Fired::as_str),
                    row.created_at_ms,
                ],
            )?;
            Ok(())
        })
    }

    pub fn scheduled_by_id(&self, id: &str) -> Result<Option<ScheduledRow>> {
        self.with_read(|conn| {
            Ok(conn
                .prepare_cached(&format!("SELECT {COLUMNS} FROM scheduled WHERE id = ?1"))?
                .query_row([id], row_at)
                .optional()?)
        })
    }

    pub fn live_scheduled(&self) -> Result<Vec<ScheduledRow>> {
        self.with_read(live_in)
    }

    pub fn scheduled_for_thread(&self, thread_id: &str) -> Result<Vec<ScheduledRow>> {
        self.with_read(|conn| {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {COLUMNS} FROM scheduled WHERE thread_id = ?1 ORDER BY due_at_ms, rowid"
            ))?;
            let rows = stmt.query_map([thread_id], row_at)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// What a watch's check found, and when it looks next. Returns false when the row is gone
    /// (cancelled while the check ran).
    pub fn record_check(&self, row: &ScheduledRow) -> Result<bool> {
        self.with_conn(|conn| {
            let changed = conn.execute(
                "UPDATE scheduled SET due_at_ms = ?2, checks = ?3, last_checked_at_ms = ?4,
                     last_exit = ?5, baseline_output = ?6, last_output = ?7, fired = ?8
                 WHERE id = ?1 AND fired IS NULL",
                params![
                    row.id,
                    row.due_at_ms,
                    row.checks,
                    row.last_checked_at_ms,
                    row.last_exit,
                    row.baseline_output,
                    row.last_output,
                    row.fired.map(Fired::as_str),
                ],
            )?;
            Ok(changed > 0)
        })
    }

    pub fn fire_scheduled(&self, id: &str, fired: Fired) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "UPDATE scheduled SET fired = ?2 WHERE id = ?1 AND fired IS NULL",
                params![id, fired.as_str()],
            )?;
            Ok(())
        })
    }

    /// Removes a row. Returns whether there was one.
    pub fn delete_scheduled(&self, id: &str) -> Result<bool> {
        self.with_conn(|conn| Ok(conn.execute("DELETE FROM scheduled WHERE id = ?1", [id])? > 0))
    }

    /// Forgets the rows of threads whose workspace was torn down: nothing can wake them now.
    pub fn drop_dead_scheduled(&self) -> Result<usize> {
        self.with_conn(|conn| {
            Ok(conn.execute(&format!("DELETE FROM scheduled WHERE NOT ({LIVE})"), [])?)
        })
    }
}
