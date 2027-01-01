//! Snoozes: threads put away until later, by their workspace's id, with when each comes back. Kept in the core so the window, a paired phone and the
//! thread's own agent all see and set the same ones. One that has run out is simply not read;
//! setting or clearing any snooze sweeps out the old ones.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::error::{Error, Result};
use crate::state::AppState;
use crate::store::Store;

/// Furthest ahead a snooze may run.
const MAX_AHEAD_MS: i64 = 60 * 24 * 60 * 60_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Snooze {
    pub id: String,
    pub until_ms: i64,
}

/// The snoozes that haven't run out, soonest back first.
pub(crate) fn live_in(conn: &Connection) -> Result<Vec<Snooze>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, until_ms FROM snoozes WHERE until_ms > ?1 ORDER BY until_ms, id",
    )?;
    let rows = stmt.query_map([crate::time::unix_ms()], |row| {
        Ok(Snooze {
            id: row.get(0)?,
            until_ms: row.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

impl Store {
    pub fn set_snooze(&self, id: &str, until_ms: Option<i64>) -> Result<()> {
        self.with_conn(|conn| {
            conn.execute(
                "DELETE FROM snoozes WHERE id = ?1 OR until_ms <= ?2",
                params![id, crate::time::unix_ms()],
            )?;
            if let Some(until_ms) = until_ms {
                conn.execute(
                    "INSERT INTO snoozes (id, until_ms) VALUES (?1, ?2)",
                    params![id, until_ms],
                )?;
            }
            Ok(())
        })
    }

    pub fn snoozes(&self) -> Result<Vec<Snooze>> {
        self.with_read(live_in)
    }
}

/// Snoozes `id` until `until_ms`, or wakes it with `None`. A time that has passed wakes it.
pub fn set(state: &AppState, id: &str, until_ms: Option<i64>) -> Result<()> {
    if id.trim().is_empty() {
        return Err(Error::Invalid("nothing to snooze".into()));
    }
    let now = crate::time::unix_ms();
    if until_ms.is_some_and(|until| until > now + MAX_AHEAD_MS) {
        return Err(Error::Invalid(
            "a snooze can be at most 60 days long".into(),
        ));
    }
    state
        .store
        .set_snooze(id, until_ms.filter(|until| *until > now))?;
    state.out.changed();
    Ok(())
}

pub mod commands {
    use tauri::State;

    use super::Snooze;
    use crate::error::Result;
    use crate::state::AppState;

    /// Snoozes a sidebar item until `until_ms`, or wakes it when that's null.
    #[tauri::command]
    #[specta::specta]
    pub async fn set_snooze(
        id: String,
        until_ms: Option<i64>,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::set(&state, &id, until_ms)
    }

    /// Brings over the snoozes an older build kept in the window's own storage. Ones already
    /// in the core win; the rest are added as they were.
    #[tauri::command]
    #[specta::specta]
    pub async fn import_snoozes(snoozes: Vec<Snooze>, state: State<'_, AppState>) -> Result<()> {
        let existing = state.store.snoozes()?;
        for snooze in snoozes {
            if existing.iter().any(|row| row.id == snooze.id) {
                continue;
            }
            if let Err(error) = super::set(&state, &snooze.id, Some(snooze.until_ms)) {
                log::warn!("importing the snooze for {}: {error}", snooze.id);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snooze_reads_until_it_runs_out_and_can_be_cleared() {
        let store = Store::in_memory().unwrap();
        let now = crate::time::unix_ms();
        store.set_snooze("w1", Some(now + 60_000)).unwrap();
        store.set_snooze("w2", Some(now - 1)).unwrap();
        assert_eq!(
            store.snoozes().unwrap(),
            [Snooze {
                id: "w1".into(),
                until_ms: now + 60_000
            }]
        );
        store.set_snooze("w1", Some(now + 120_000)).unwrap();
        assert_eq!(store.snoozes().unwrap()[0].until_ms, now + 120_000);
        store.set_snooze("w1", None).unwrap();
        assert!(store.snoozes().unwrap().is_empty());
    }
}
