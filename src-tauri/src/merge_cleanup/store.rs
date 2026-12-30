//! `delete_when_merged`: the threads to delete once their branch's pull request is merged.

use rusqlite::Connection;

use crate::error::Result;
use crate::store::{Store, query_all};

const LIVE: &str = "SELECT thread_id FROM delete_when_merged
     WHERE thread_id IN (
         SELECT id FROM threads WHERE workspace_id IN (SELECT id FROM live_workspaces)
     )
     ORDER BY rowid";

/// The live workspaces' threads that are to go once merged.
pub(crate) fn live_in(conn: &Connection) -> Result<Vec<String>> {
    query_all(conn, LIVE, |row| row.get(0))
}

impl Store {
    pub fn set_delete_when_merged(&self, thread_id: &str, on: bool) -> Result<()> {
        self.with_conn(|conn| {
            if on {
                conn.execute(
                    "INSERT INTO delete_when_merged (thread_id) VALUES (?1)
                     ON CONFLICT(thread_id) DO NOTHING",
                    [thread_id],
                )?;
            } else {
                conn.execute(
                    "DELETE FROM delete_when_merged WHERE thread_id = ?1",
                    [thread_id],
                )?;
            }
            Ok(())
        })
    }

    pub fn threads_deleting_when_merged(&self) -> Result<Vec<String>> {
        self.with_read(live_in)
    }
}
