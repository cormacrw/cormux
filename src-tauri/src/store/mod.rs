#[cfg(test)]
pub mod fixtures;
pub mod migrate;
pub mod types;
pub(crate) mod writer;

use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension};

use crate::error::{Error, Result};
use crate::model::{ThreadRole, ThreadStatus, WorkspaceKind, WorkspaceLifecycle};
pub use migrate::RustMigration;
use types::{RepoRecord, ThreadPicks, ThreadRow, WorkspaceRow};

const STATEMENT_CACHE: usize = 64;
/// Read-only connections: enough that a long read leaves others free, few enough that each
/// one's page cache stays warm.
const READERS: usize = 3;
const BUSY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
/// How long quitting waits for a reader before leaving the WAL as it is.
const QUIT_CHECKPOINT_WAIT: std::time::Duration = std::time::Duration::from_millis(100);
/// Bytes the WAL is truncated to after a checkpoint resets it: a few autocheckpoints' worth.
const WAL_SIZE_LIMIT: i64 = 16 * 1024 * 1024;

#[derive(Clone)]
pub struct Store {
    conn: Arc<writer::Shared>,
    /// WAL lets reads run beside the writer, so a long read can't hold up the engine pumps, and
    /// there are a few, so one long read (a usage export, the dashboard, a long thread's page)
    /// doesn't hold up snapshots and other threads' reads. In-memory stores have none and read
    /// through `conn`.
    readers: Arc<Vec<Mutex<Connection>>>,
    /// Which reader a read waits for when all are busy.
    next_reader: Arc<std::sync::atomic::AtomicUsize>,
    settings: Arc<crate::settings::SettingsCache>,
}

impl Store {
    /// Migrates with the SQL files and `rust` interleaved in version order.
    pub fn open(path: &Path, rust: &[RustMigration]) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let (conn, applied) = configure(Connection::open(path)?, rust)?;
        if applied > 0 {
            check_foreign_keys_aside(path);
        }
        optimize_aside(path);
        // After the migrations, which they mustn't race.
        let readers = (0..READERS)
            .map(|_| {
                let reader = Connection::open(path)?;
                tune(&reader)?;
                reader.pragma_update(None, "query_only", true)?;
                Ok(Mutex::new(reader))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            conn: writer::Shared::new(conn),
            readers: Arc::new(readers),
            next_reader: Arc::default(),
            settings: Arc::default(),
        })
    }

    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Ok(Self {
            conn: writer::Shared::new(configure(Connection::open_in_memory()?, &[])?.0),
            readers: Arc::default(),
            next_reader: Arc::default(),
            settings: Arc::default(),
        })
    }

    /// The writing connection. Streamed chunks waiting in a batch are committed first (see
    /// [`writer`]), so every other write lands on a commit of its own, after them.
    pub(crate) fn with_conn<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.conn.with_conn(f)
    }

    /// Saves a transcript row and returns its seq; see [`writer`]. A streamed chunk
    /// (`batched`) joins the batch committed within [`writer::BATCH_WINDOW`].
    pub(crate) fn append_row(
        &self,
        thread_id: &str,
        kind: &str,
        payload: &str,
        batched: bool,
    ) -> Result<i64> {
        self.conn.append(thread_id, kind, payload, batched)
    }

    /// Commits the streamed chunks waiting in a batch, so a read sees them.
    pub fn commit_batch(&self) -> Result<()> {
        self.conn.commit()
    }

    #[cfg(test)]
    pub(crate) fn writer(&self) -> &writer::Shared {
        &self.conn
    }

    /// For the app quitting, which exits without dropping the store: commits the last chunks
    /// (and every write after, at once; see [`writer`]), lets SQLite update its statistics, and
    /// empties the WAL so the next launch starts small. The checkpoint waits at most
    /// `QUIT_CHECKPOINT_WAIT` for a reader mid-read; one it can't finish leaves the WAL for the
    /// next checkpoint.
    pub fn close_out(&self) -> Result<()> {
        self.conn.close_out()?;
        self.with_conn(|conn| {
            conn.execute_batch("PRAGMA analysis_limit = 400; PRAGMA optimize;")?;
            conn.busy_timeout(QUIT_CHECKPOINT_WAIT)?;
            let checkpointed = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
            conn.busy_timeout(BUSY_TIMEOUT)?;
            if let Err(error) = checkpointed {
                log::warn!("emptying the WAL at quit: {error}");
            }
            Ok(())
        })
    }

    /// Runs one statement that writes, for the callers that don't need the changed count. Each
    /// caller's SQL is a constant, so the prepared statement is kept for next time.
    pub(crate) fn execute(&self, sql: &str, params: impl rusqlite::Params) -> Result<()> {
        self.with_conn(|conn| {
            conn.prepare_cached(sql)?.execute(params)?;
            Ok(())
        })
    }

    /// Like `with_conn`, inside a transaction that commits only if `f` succeeds, so a write
    /// of several statements lands whole or not at all.
    pub(crate) fn with_tx<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with_conn(|conn| {
            let tx = conn.unchecked_transaction()?;
            let value = f(&tx)?;
            tx.commit()?;
            Ok(value)
        })
    }

    /// Reads on the first free reader, or waits its turn for one when every reader is busy.
    pub(crate) fn with_read<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        if self.readers.is_empty() {
            return self.with_conn(f);
        }
        for reader in self.readers.iter() {
            if let Ok(conn) = reader.try_lock() {
                return f(&conn);
            }
        }
        let next = self
            .next_reader
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            % self.readers.len();
        let conn = self.readers[next]
            .lock()
            .map_err(|error| Error::Store(error.to_string()))?;
        f(&conn)
    }

    /// Runs store work off the async runtime, for reads too big to do on a worker.
    pub async fn blocking<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = self.clone();
        tokio::task::spawn_blocking(move || f(&store)).await?
    }

    /// Where `Settings` keeps what it last read; every write below drops it.
    pub(crate) fn settings_cache(&self) -> &crate::settings::SettingsCache {
        &self.settings
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        let written = self.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            rusqlite::params![key, value],
        );
        self.settings.invalidate();
        written
    }

    pub fn set_settings(&self, rows: &[(&str, String)]) -> Result<()> {
        let written = self.with_tx(|conn| {
            let mut stmt = conn.prepare_cached(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            )?;
            for (key, value) in rows {
                stmt.execute(rusqlite::params![key, value])?;
            }
            Ok(())
        });
        self.settings.invalidate();
        written
    }

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        self.with_read(|conn| {
            query_one(
                conn,
                "SELECT value FROM settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
        })
    }

    pub fn repos(&self) -> Result<Vec<RepoRecord>> {
        self.with_read(repos_in)
    }

    pub fn repo_by_id(&self, repo_id: &str) -> Result<Option<RepoRecord>> {
        self.with_read(|conn| {
            query_one(
                conn,
                &format!("{REPO_COLUMNS} WHERE r.id = ?1"),
                [repo_id],
                row_to_repo,
            )
        })
    }

    pub fn repo(&self, repo_id: &str) -> Result<RepoRecord> {
        self.repo_by_id(repo_id)?
            .ok_or_else(|| Error::unknown_repo(repo_id))
    }

    pub fn upsert_repo(&self, repo: &RepoRecord) -> Result<()> {
        self.with_tx(|conn| {
            conn.execute(
                "INSERT INTO repos (id, path, name, default_branch) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(id) DO UPDATE SET path = excluded.path, name = excluded.name,
                    default_branch = excluded.default_branch",
                rusqlite::params![repo.id, repo.path, repo.name, repo.default_branch],
            )?;
            conn.execute(
                "INSERT INTO repo_config
                    (repo_id, setup_commands, run_command, single_instance, thumbnail, copy_paths)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(repo_id) DO UPDATE SET setup_commands = excluded.setup_commands,
                    run_command = excluded.run_command, single_instance = excluded.single_instance,
                    thumbnail = excluded.thumbnail, copy_paths = excluded.copy_paths",
                rusqlite::params![
                    repo.id,
                    repo.setup_commands,
                    repo.run_command,
                    repo.single_instance,
                    repo.thumbnail,
                    repo.copy_paths
                ],
            )?;
            Ok(())
        })
    }

    #[cfg(test)]
    pub fn insert_workspace(&self, workspace: &WorkspaceRow) -> Result<()> {
        self.with_conn(|conn| write_workspace(conn, workspace))
    }

    pub fn insert_workspace_with_thread(
        &self,
        workspace: &WorkspaceRow,
        thread: &ThreadRow,
        picks: &ThreadPicks,
        setup_message: &str,
    ) -> Result<()> {
        self.with_tx(|conn| {
            write_workspace(conn, workspace)?;
            write_thread(conn, thread)?;
            conn.execute(
                "UPDATE threads SET model = ?1, effort = ?2 WHERE id = ?3",
                rusqlite::params![picks.model, picks.effort, thread.id],
            )?;
            conn.execute(
                "UPDATE workspaces SET setup_message = ?1 WHERE id = ?2",
                rusqlite::params![setup_message, workspace.id],
            )?;
            Ok(())
        })
    }

    pub fn workspace(&self, workspace_id: &str) -> Result<WorkspaceRow> {
        self.workspace_by_id(workspace_id)?
            .ok_or_else(|| Error::unknown_workspace(workspace_id))
    }

    pub fn workspace_by_id(&self, workspace_id: &str) -> Result<Option<WorkspaceRow>> {
        self.with_read(|conn| {
            query_one(
                conn,
                &select_workspaces("workspaces", "WHERE w.id = ?1"),
                [workspace_id],
                row_to_workspace,
            )
        })
    }

    pub fn live_workspaces(&self) -> Result<Vec<WorkspaceRow>> {
        self.with_read(live_workspaces_in)
    }

    pub fn workspace_threads(&self) -> Result<Vec<ThreadRow>> {
        self.with_read(workspace_threads_in)
    }

    /// Every open thread with work to finish (see [`ThreadStatus::is_unfinished`]), scratches'
    /// included, each with its workspace's name: what quitting would cut off.
    pub fn unfinished_threads(&self) -> Result<Vec<(ThreadRow, String)>> {
        let statuses = [
            ThreadStatus::Running,
            ThreadStatus::Provisioning,
            ThreadStatus::Paused,
        ];
        debug_assert!(statuses.iter().all(|status| status.is_unfinished()));
        self.with_read(|conn| {
            let mut stmt = conn.prepare_cached(&format!(
                "SELECT {}, w.name FROM threads t JOIN workspaces w ON w.id = t.workspace_id
                 WHERE t.closed_at IS NULL AND t.status IN (?1, ?2, ?3)
                 ORDER BY t.created_at, t.rowid",
                thread_columns("t")
            ))?;
            let rows = stmt.query_map(statuses.map(ThreadStatus::as_str), |row| {
                Ok((row_to_thread(row)?, row.get(THREAD_WIDTH)?))
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    }

    /// Runs `f` in one read transaction, so a write landing midway can't hand back rows that
    /// disagree (a thread whose workspace isn't in the same read).
    pub(crate) fn read_consistent<T>(&self, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with_read(|conn| {
            let tx = conn.unchecked_transaction()?;
            f(&tx)
        })
    }

    pub fn threads_for_workspace(&self, workspace_id: &str) -> Result<Vec<ThreadRow>> {
        self.with_read(|conn| {
            query_rows(conn, &select_threads(
                "threads",
                "WHERE t.workspace_id = ?1 AND t.closed_at IS NULL ORDER BY t.created_at, t.rowid",
            ), [workspace_id], row_to_thread)
        })
    }

    /// The workspace's own thread (see [`ThreadRow::is_own`]): the one git steps are recorded in.
    pub fn own_thread(&self, workspace_id: &str) -> Result<Option<ThreadRow>> {
        let threads = self.threads_for_workspace(workspace_id)?;
        Ok(types::own_threads(&threads).first().copied().cloned())
    }

    /// One of the thread's text columns; `None` when it's unset or there's no such thread.
    fn thread_text(&self, column: &'static str, thread_id: &str) -> Result<Option<String>> {
        self.with_read(|conn| {
            let sql = format!("SELECT {column} FROM threads WHERE id = ?1");
            Ok(query_one(conn, &sql, [thread_id], |row| row.get(0))?.flatten())
        })
    }

    pub fn set_thread_session(&self, thread_id: &str, session_id: &str) -> Result<()> {
        self.execute(
            "UPDATE threads SET session_id = ?1 WHERE id = ?2",
            rusqlite::params![session_id, thread_id],
        )
    }

    /// Forgets the engine session so the next prompt starts a fresh one; the transcript stays.
    pub fn clear_thread_session(&self, thread_id: &str) -> Result<()> {
        self.execute(
            "UPDATE threads SET session_id = NULL, used_tokens = NULL, context_size = NULL
                 WHERE id = ?1",
            [thread_id],
        )
    }

    pub fn thread_session(&self, thread_id: &str) -> Result<Option<String>> {
        self.thread_text("session_id", thread_id)
    }

    /// The model the user picked for the thread; `None` means the engine's default.
    pub fn thread_model(&self, thread_id: &str) -> Result<Option<String>> {
        self.thread_text("model", thread_id)
    }

    pub fn set_thread_model(&self, thread_id: &str, model: Option<&str>) -> Result<()> {
        self.execute(
            "UPDATE threads SET model = ?1 WHERE id = ?2",
            rusqlite::params![model, thread_id],
        )
    }

    /// The effort level the user picked for the thread; `None` means the engine's default.
    pub fn thread_effort(&self, thread_id: &str) -> Result<Option<String>> {
        self.thread_text("effort", thread_id)
    }

    pub fn set_thread_effort(&self, thread_id: &str, effort: Option<&str>) -> Result<()> {
        self.execute(
            "UPDATE threads SET effort = ?1 WHERE id = ?2",
            rusqlite::params![effort, thread_id],
        )
    }

    pub fn set_thread_usage(
        &self,
        thread_id: &str,
        used_tokens: u64,
        context_size: u64,
        cost_usd: Option<f64>,
    ) -> Result<()> {
        self.execute(
            "UPDATE threads SET used_tokens = ?1, context_size = ?2, cost_usd = ?3 WHERE id = ?4",
            rusqlite::params![used_tokens as i64, context_size as i64, cost_usd, thread_id],
        )
    }

    #[cfg(test)]
    pub fn upsert_thread(&self, thread: &ThreadRow) -> Result<()> {
        self.with_conn(|conn| write_thread(conn, thread))
    }

    pub fn thread_by_id(&self, thread_id: &str) -> Result<Option<ThreadRow>> {
        self.with_read(|conn| {
            query_one(
                conn,
                &select_threads("threads", "WHERE t.id = ?1"),
                [thread_id],
                row_to_thread,
            )
        })
    }
}

fn write_workspace(conn: &Connection, workspace: &WorkspaceRow) -> Result<()> {
    conn.execute(
        "INSERT INTO workspaces (
            id, repo_id, name, branch, base, worktree_path, status,
            summary, summary_at, kind, pr_number, pr_html_url, run_command
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        rusqlite::params![
            workspace.id,
            workspace.repo_id,
            workspace.name,
            workspace.branch,
            workspace.base,
            workspace.worktree_path,
            workspace.status.as_str(),
            workspace.summary,
            workspace.summary_at,
            workspace.kind.as_str(),
            workspace.pr_number,
            workspace.pr_html_url,
            workspace.run_command,
        ],
    )?;
    Ok(())
}

fn write_thread(conn: &Connection, thread: &ThreadRow) -> Result<()> {
    conn.execute(
        "INSERT INTO threads (id, workspace_id, title, engine, session_id, status,
            used_tokens, context_size, cost_usd, retired, parent_thread_id, role, started_by_thread_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET title = excluded.title, engine = excluded.engine,
            session_id = excluded.session_id, status = excluded.status,
            used_tokens = excluded.used_tokens, context_size = excluded.context_size,
            cost_usd = excluded.cost_usd, retired = excluded.retired",
        rusqlite::params![
            thread.id,
            thread.workspace_id,
            thread.title,
            thread.engine,
            thread.session_id,
            thread.status.as_str(),
            thread.used_tokens,
            thread.context_size,
            thread.cost_usd,
            thread.retired as i64,
            thread.parent_thread_id,
            thread.role.map(ThreadRole::as_str),
            thread.started_by_thread_id,
        ],
    )?;
    Ok(())
}

/// The connection, migrated, and how many migrations that took.
fn configure(conn: Connection, rust: &[RustMigration]) -> Result<(Connection, usize)> {
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    tune(&conn)?;
    let applied = migrate::run(&conn, rust)?;
    Ok((conn, applied))
}

/// Lets SQLite gather the statistics its planner lacks, as it recommends for a connection that
/// stays open: bounded by `analysis_limit` (a tenth of a second on a 140 MB database), on its
/// own thread and connection since the store opens on the main thread. On a copy of the real
/// database the hot queries' plans on `thread_events` came out the same with the statistics.
fn optimize_aside(path: &Path) {
    let path = path.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("cormux-optimize".into())
        .spawn(move || {
            let optimized = Connection::open(&path)
                .map_err(Error::from)
                .and_then(|conn| {
                    conn.busy_timeout(BUSY_TIMEOUT)?;
                    conn.execute_batch("PRAGMA analysis_limit = 400; PRAGMA optimize = 0x10002;")?;
                    Ok(())
                });
            if let Err(error) = optimized {
                log::warn!("optimizing the database: {error}");
            }
        });
    if let Err(error) = spawned {
        log::warn!("starting the database optimizer: {error}");
    }
}

/// The foreign-key check after a migration reads every table (a third of a second on a large
/// database with a cold cache), and the store opens on the main thread at launch, so it runs on
/// its own thread and connection. It only logs.
fn check_foreign_keys_aside(path: &Path) {
    let path = path.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("cormux-fk-check".into())
        .spawn(move || {
            let checked = Connection::open_with_flags(
                &path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(Error::from)
            .and_then(|conn| migrate::check_foreign_keys(&conn));
            if let Err(error) = checked {
                log::warn!("checking foreign keys after migrating: {error}");
            }
        });
    if let Err(error) = spawned {
        log::warn!("starting the foreign key check: {error}");
    }
}

/// Trades a power cut losing the newest commits (never corruption, under WAL) for no sync per
/// commit, and keeps pages and temp tables in memory. A connection that finds the database
/// locked (the other one checkpointing, another process reading) waits for it rather than
/// failing. The WAL is cut back to `WAL_SIZE_LIMIT` once a checkpoint empties it; without a
/// limit it keeps whatever size it last grew to (79 MB was seen).
fn tune(conn: &Connection) -> Result<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "journal_size_limit", WAL_SIZE_LIMIT)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", -16_000)?;
    conn.pragma_update(None, "mmap_size", 256_i64 * 1024 * 1024)?;
    conn.pragma_update(None, "temp_store", "MEMORY")?;
    conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE);
    Ok(())
}

const REPO_COLUMNS: &str = "SELECT r.id, r.path, r.name, r.default_branch,
        COALESCE(c.setup_commands, ''), c.run_command, COALESCE(c.single_instance, 0) != 0,
        c.thumbnail, COALESCE(c.copy_paths, '')
     FROM repos r LEFT JOIN repo_config c ON c.repo_id = r.id";

fn row_to_repo(row: &rusqlite::Row<'_>) -> rusqlite::Result<RepoRecord> {
    Ok(RepoRecord {
        id: row.get(0)?,
        path: row.get(1)?,
        name: row.get(2)?,
        default_branch: row
            .get::<_, Option<String>>(3)?
            .filter(|branch| !branch.trim().is_empty())
            .unwrap_or_else(|| crate::model::FALLBACK_DEFAULT_BRANCH.into()),
        setup_commands: row.get(4)?,
        run_command: row.get(5)?,
        single_instance: row.get(6)?,
        thumbnail: row.get(7)?,
        copy_paths: row.get(8)?,
    })
}

/// `WorkspaceRow`'s columns, in the order `workspace_at` reads them.
const WORKSPACE_FIELDS: [&str; 16] = [
    "id",
    "repo_id",
    "name",
    "branch",
    "base",
    "worktree_path",
    "status",
    "created_at",
    "summary",
    "summary_at",
    "kind",
    "pr_number",
    "pr_html_url",
    "archived_at",
    "run_command",
    "merged_pr_number",
];

/// `ThreadRow`'s columns, in the order `thread_at` reads them.
const THREAD_FIELDS: [&str; 13] = [
    "id",
    "workspace_id",
    "title",
    "role",
    "engine",
    "session_id",
    "status",
    "used_tokens",
    "context_size",
    "cost_usd",
    "retired",
    "parent_thread_id",
    "started_by_thread_id",
];

fn qualified(alias: &str, fields: &[&str]) -> String {
    fields
        .iter()
        .map(|field| format!("{alias}.{field}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The select list `workspace_at` reads, from a workspace table aliased `alias`.
pub(crate) fn workspace_columns(alias: &str) -> String {
    qualified(alias, &WORKSPACE_FIELDS)
}

/// The select list `thread_at` reads, from a thread table aliased `alias`.
pub(crate) fn thread_columns(alias: &str) -> String {
    qualified(alias, &THREAD_FIELDS)
}

/// How many columns `thread_columns` selects, where a joined row's next table starts.
pub(crate) const THREAD_WIDTH: usize = THREAD_FIELDS.len();

fn select_workspaces(from: &str, rest: &str) -> String {
    format!("SELECT {} FROM {from} w {rest}", workspace_columns("w"))
}

fn select_threads(from: &str, rest: &str) -> String {
    format!("SELECT {} FROM {from} t {rest}", thread_columns("t"))
}

pub(crate) fn thread_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<ThreadRow> {
    Ok(ThreadRow {
        id: row.get(at)?,
        workspace_id: row.get(at + 1)?,
        title: row.get(at + 2)?,
        role: ThreadRole::parse(row.get::<_, Option<String>>(at + 3)?.as_deref()),
        engine: row.get(at + 4)?,
        session_id: row.get(at + 5)?,
        status: ThreadStatus::parse(&row.get::<_, String>(at + 6)?),
        used_tokens: row.get(at + 7)?,
        context_size: row.get(at + 8)?,
        cost_usd: row.get(at + 9)?,
        retired: row.get::<_, i64>(at + 10)? != 0,
        parent_thread_id: row.get(at + 11)?,
        started_by_thread_id: row.get(at + 12)?,
    })
}

fn row_to_thread(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadRow> {
    thread_at(row, 0)
}

pub(crate) fn workspace_at(row: &rusqlite::Row<'_>, at: usize) -> rusqlite::Result<WorkspaceRow> {
    Ok(WorkspaceRow {
        id: row.get(at)?,
        repo_id: row.get(at + 1)?,
        name: row.get(at + 2)?,
        branch: row.get(at + 3)?,
        base: row.get(at + 4)?,
        worktree_path: row.get(at + 5)?,
        status: WorkspaceLifecycle::parse(&row.get::<_, String>(at + 6)?),
        created_at_ms: crate::time::sqlite_to_unix_ms(&row.get::<_, String>(at + 7)?),
        summary: row.get(at + 8)?,
        summary_at: row.get(at + 9)?,
        kind: WorkspaceKind::parse(row.get::<_, Option<String>>(at + 10)?.as_deref()),
        pr_number: row.get(at + 11)?,
        pr_html_url: row.get(at + 12)?,
        archived_at: row.get(at + 13)?,
        run_command: row.get(at + 14)?,
        merged_pr_number: row.get(at + 15)?,
    })
}

fn row_to_workspace(row: &rusqlite::Row<'_>) -> rusqlite::Result<WorkspaceRow> {
    workspace_at(row, 0)
}

pub(crate) fn query_all<T>(
    conn: &Connection,
    sql: &str,
    f: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    query_rows(conn, sql, [], f)
}

/// Every row `sql` selects for `params`.
pub(crate) fn query_rows<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    f: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut stmt = conn.prepare_cached(sql)?;
    let rows = stmt.query_map(params, f)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The one row `sql` selects for `params`, or `None` when there isn't one.
pub(crate) fn query_one<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    f: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Option<T>> {
    Ok(conn.prepare_cached(sql)?.query_row(params, f).optional()?)
}

/// The one row an `INSERT … RETURNING` hands back. The statement is stepped to its end rather
/// than reset after the row (as `query_row` does): SQLite only runs the WAL's autocheckpoint
/// from a step that finishes, so a write read with `query_row` never checkpoints, and the WAL
/// grows without bound under a stream of them.
pub(crate) fn insert_returning<T>(
    conn: &Connection,
    sql: &str,
    params: impl rusqlite::Params,
    f: impl FnOnce(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<T> {
    let mut stmt = conn.prepare_cached(sql)?;
    let mut rows = stmt.query(params)?;
    let value = match rows.next()? {
        Some(row) => f(row)?,
        None => return Err(rusqlite::Error::QueryReturnedNoRows.into()),
    };
    while rows.next()?.is_some() {}
    Ok(value)
}

pub(crate) fn settings_in(conn: &Connection) -> Result<Vec<(String, String)>> {
    query_all(conn, "SELECT key, value FROM settings", |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
}

pub(crate) fn repos_in(conn: &Connection) -> Result<Vec<RepoRecord>> {
    query_all(conn, REPO_COLUMNS, row_to_repo)
}

pub(crate) fn live_workspaces_in(conn: &Connection) -> Result<Vec<WorkspaceRow>> {
    query_all(
        conn,
        &select_workspaces("live_workspaces", "ORDER BY w.position"),
        row_to_workspace,
    )
}

pub(crate) fn workspace_threads_in(conn: &Connection) -> Result<Vec<ThreadRow>> {
    query_all(
        conn,
        &select_threads(
            "visible_threads",
            "WHERE t.workspace_id IN (SELECT id FROM live_workspaces)
             ORDER BY t.created_at, t.position",
        ),
        row_to_thread,
    )
}

#[cfg(test)]
mod tests {
    use super::fixtures::{repo, thread};
    use super::*;

    #[test]
    fn reads_go_to_their_own_connection_and_see_committed_writes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("cormux.db"), &[]).unwrap();
        store.set_setting("k", "v").unwrap();
        assert_eq!(store.get_setting("k").unwrap().as_deref(), Some("v"));
        let refused = store.with_read(|conn| Ok(conn.execute("DELETE FROM settings", [])?));
        assert!(refused.is_err(), "the reader is read-only");
    }

    /// `CORMUX_BENCH_DB=/path/to/a/copy.db cargo test --release --lib open_timing -- --ignored
    /// --nocapture`: what opening an up-to-date database costs at launch, and what the
    /// foreign-key check it used to run every time costs.
    #[test]
    #[ignore = "benchmark; prints timings"]
    fn open_timing() {
        use std::time::Instant;
        let Ok(source) = std::env::var("CORMUX_BENCH_DB") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        std::fs::copy(source, &path).unwrap();
        let rust = crate::state::RUST_MIGRATIONS;
        drop(Store::open(&path, rust).unwrap());
        let start = Instant::now();
        let store = Store::open(&path, rust).unwrap();
        eprintln!("open, nothing to migrate: {:?}", start.elapsed());
        let start = Instant::now();
        store.with_conn(migrate::check_foreign_keys).unwrap();
        eprintln!("foreign key check: {:?}", start.elapsed());
    }

    /// `cargo test --release --lib execute_timing -- --ignored --nocapture`: one `execute`,
    /// the statement most of the store's writes go through.
    #[test]
    #[ignore = "benchmark; prints timings"]
    fn execute_timing() {
        use std::time::Instant;
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        const N: u32 = 20_000;
        let start = Instant::now();
        for i in 0..N {
            store
                .set_thread_usage("t1", u64::from(i), 1000, Some(0.5))
                .unwrap();
        }
        let took = start.elapsed();
        eprintln!(
            "{N} executes: {took:?} ({:.2} us each)",
            took.as_secs_f64() * 1e6 / f64::from(N)
        );
    }

    /// Bug: there was one reader, so a long read (a usage export, the dashboard) held up every
    /// snapshot and thread read until it finished.
    #[test]
    fn a_long_read_leaves_other_reads_free() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("cormux.db"), &[]).unwrap();
        store.set_setting("k", "v").unwrap();
        let (held, hold) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let long = store.clone();
        let reading = std::thread::spawn(move || {
            long.with_read(|_| {
                held.send(()).unwrap();
                released.recv().unwrap();
                Ok(())
            })
            .unwrap();
        });
        hold.recv().unwrap();
        let (answered, answer) = std::sync::mpsc::channel();
        let other = store.clone();
        std::thread::spawn(move || answered.send(other.get_setting("k").unwrap()).unwrap());
        let got = answer.recv_timeout(std::time::Duration::from_secs(2));
        release.send(()).unwrap();
        reading.join().unwrap();
        assert_eq!(
            got,
            Ok(Some("v".to_string())),
            "the read waited on the long one"
        );
    }

    #[test]
    fn closing_out_commits_the_last_chunks_and_empties_the_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        let store = Store::open(&path, &[]).unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        store.append_chunk("t1", "message", "{}").unwrap();
        store.close_out().unwrap();
        let saved: i64 = Connection::open(&path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM thread_events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(saved, 1);
        let wal = std::fs::metadata(path.with_extension("db-wal")).map_or(0, |m| m.len());
        assert_eq!(wal, 0);
    }

    /// Bug: quitting waited up to the 5 s busy timeout for a reader mid-read before it could
    /// truncate the WAL.
    #[test]
    fn closing_out_doesnt_wait_for_a_reader() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cormux.db");
        let store = Store::open(&path, &[]).unwrap();
        store.set_setting("k", "v").unwrap();
        let reading = Connection::open(&path).unwrap();
        reading.execute_batch("BEGIN").unwrap();
        let _: i64 = reading
            .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
            .unwrap();
        store.set_setting("k", "w").unwrap();
        let start = std::time::Instant::now();
        store.close_out().unwrap();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(1),
            "closing out took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn unfinished_threads_are_the_open_ones_with_work_left_named_by_workspace() {
        use ThreadStatus::{Idle, Paused, Provisioning, Running};
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Running);
        store.seed_workspace("w2", WorkspaceLifecycle::Provisioning);
        store.seed_thread("busy", "w1", Running);
        store.seed_thread("held", "w1", Paused);
        store.seed_thread("done", "w1", Idle);
        store.seed_thread("setup", "w2", Provisioning);
        store.seed_thread("shut", "w1", Running);
        store
            .with_conn(|conn| {
                conn.execute(
                    "UPDATE threads SET closed_at = datetime('now') WHERE id = 'shut'",
                    [],
                )?;
                Ok(())
            })
            .unwrap();

        let found: Vec<(String, String)> = store
            .unfinished_threads()
            .unwrap()
            .into_iter()
            .map(|(thread, workspace)| (thread.id, workspace))
            .collect();
        let mut ids: Vec<&str> = found.iter().map(|(id, _)| id.as_str()).collect();
        ids.sort_unstable();
        assert_eq!(ids, ["busy", "held", "setup"]);
        assert!(found.contains(&("setup".into(), "w2".into())));
    }

    #[test]
    fn idling_a_thread_settles_its_workspace_from_the_siblings() {
        use ThreadStatus::{Idle, Running};
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Running);
        store.seed_thread("a", "w1", Running);
        store.seed_thread("b", "w1", Running);
        let status = |store: &Store| store.workspace_by_id("w1").unwrap().unwrap().status;

        store.set_thread_status("a", Idle).unwrap();
        assert_eq!(status(&store), WorkspaceLifecycle::Running);
        store.set_thread_status("b", Idle).unwrap();
        assert_eq!(status(&store), WorkspaceLifecycle::Idle);
        store.set_thread_status("a", Running).unwrap();
        assert_eq!(status(&store), WorkspaceLifecycle::Running);

        store.archive_workspace("w1").unwrap();
        store.set_thread_status("a", Idle).unwrap();
        assert_eq!(status(&store), WorkspaceLifecycle::Running);
    }

    #[test]
    fn a_thread_moving_leaves_a_workspace_in_setup_or_teardown_alone() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Provisioning);
        store.seed_thread("a", "w1", ThreadStatus::Running);
        for held in [
            WorkspaceLifecycle::Provisioning,
            WorkspaceLifecycle::ProvisioningFailed,
            WorkspaceLifecycle::TearingDown,
        ] {
            store.set_workspace_status("w1", held).unwrap();
            store.set_thread_status("a", ThreadStatus::Idle).unwrap();
            store.set_thread_status("a", ThreadStatus::Running).unwrap();
            assert_eq!(store.workspace_by_id("w1").unwrap().unwrap().status, held);
        }
    }

    #[test]
    fn thread_session_and_model_survive_an_upsert() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Idle);
        store.seed_thread("lead", "w1", ThreadStatus::Running);
        store.set_thread_session("lead", "sess-1").unwrap();
        store
            .set_thread_usage("lead", 900, 1000, Some(0.5))
            .unwrap();
        store.clear_thread_session("lead").unwrap();
        assert_eq!(store.thread_session("lead").unwrap(), None);

        assert_eq!(store.thread_model("lead").unwrap(), None);
        store.set_thread_model("lead", Some("opus")).unwrap();
        let lead = store.thread_by_id("lead").unwrap().unwrap();
        store.upsert_thread(&lead).unwrap();
        assert_eq!(store.thread_model("lead").unwrap().as_deref(), Some("opus"));
        store.set_thread_model("lead", None).unwrap();
        assert_eq!(store.thread_model("lead").unwrap(), None);

        assert_eq!(store.thread_effort("lead").unwrap(), None);
        store.set_thread_effort("lead", Some("high")).unwrap();
        assert_eq!(
            store.thread_effort("lead").unwrap().as_deref(),
            Some("high")
        );
        store.set_thread_effort("lead", None).unwrap();
        assert_eq!(store.thread_effort("lead").unwrap(), None);
        let lead = store.thread_by_id("lead").unwrap().unwrap();
        assert_eq!((lead.used_tokens, lead.context_size), (None, None));
    }

    #[test]
    fn rows_read_back_as_written() {
        let store = Store::in_memory().unwrap();
        store
            .upsert_repo(&RepoRecord {
                setup_commands: "pnpm install".into(),
                run_command: Some("pnpm dev".into()),
                ..repo("r1")
            })
            .unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Ready);
        store.seed_thread("t1", "w1", ThreadStatus::Idle);

        store
            .set_workspace_summary("w1", "Working on login.")
            .unwrap();
        let row = store.workspace_by_id("w1").unwrap().unwrap();
        assert_eq!(row.summary.as_deref(), Some("Working on login."));
        assert!(row.summary_at.is_some());
        assert_eq!(row.status, WorkspaceLifecycle::Ready);

        let repo = store.repo_by_id("r1").unwrap().unwrap();
        assert_eq!(repo.run_command.as_deref(), Some("pnpm dev"));
        assert!(store.repo_by_id("nope").unwrap().is_none());
        assert!(matches!(store.repo("nope"), Err(Error::Invalid(_))));
        assert_eq!(store.own_thread("w1").unwrap().unwrap().id, "t1");
        assert!(store.own_thread("w2").unwrap().is_none());
        assert_eq!(store.threads_for_workspace("w1").unwrap().len(), 1);
        assert!(store.threads_for_workspace("w2").unwrap().is_empty());
        assert_eq!(
            store.workspace_threads().unwrap(),
            [thread("t1", "w1", ThreadStatus::Idle)]
        );
    }

    /// TS used to resolve a blank default branch itself (to `main`, where the core kept `""`).
    #[test]
    fn a_repo_without_a_recorded_default_branch_reads_as_main() {
        let store = Store::in_memory().unwrap();
        store.upsert_repo(&super::fixtures::repo("r1")).unwrap();
        for stored in [None, Some(""), Some("  ")] {
            store
                .execute("UPDATE repos SET default_branch = ?1", [stored])
                .unwrap();
            assert_eq!(store.repo("r1").unwrap().default_branch, "main");
        }
    }
}
