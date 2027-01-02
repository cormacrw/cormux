use rusqlite::{Connection, OptionalExtension};

use crate::error::{Error, Result};

struct Migration {
    /// The file name without `.sql`; the number it starts with is the version (see [`version`]).
    name: &'static str,
    sql: &'static str,
}

/// A migration that rewrites rows in Rust rather than running a file. The module whose rows it
/// reads supplies it, and it runs in version order with the files.
pub struct RustMigration {
    /// Named like a file, so the number it starts with is its version.
    pub name: &'static str,
    pub run: fn(&Connection) -> Result<()>,
}

/// The last migration numbered in sequence. Two branches adding one each took the same next
/// number, so every later one is numbered by when it was written: `YYYYMMDDHHMMSS_name`, in
/// UTC. Those are all far larger, so the numbered ones still run first.
#[cfg(test)]
const LAST_NUMBERED: i64 = 43;

/// The number a migration's name starts with, up to its first `_`.
fn version(name: &str) -> i64 {
    name.split_once('_')
        .and_then(|(number, _)| number.parse().ok())
        .expect("a migration's name starts with its version and an underscore")
}

/// Why `name` isn't a valid migration name, if it isn't: three digits up to
/// [`LAST_NUMBERED`], else a real `YYYYMMDDHHMMSS` timestamp, then `_` and a description.
#[cfg(test)]
pub fn misnamed(name: &str) -> Option<String> {
    let Some((number, rest)) = name.split_once('_') else {
        return Some(format!("{name}: no `_` after its version"));
    };
    if rest.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return Some(format!("{name}: should be `YYYYMMDDHHMMSS_description`"));
    }
    let value = |range: std::ops::Range<usize>| number[range].parse::<u32>().unwrap_or(0);
    match number.len() {
        3 if version(name) <= LAST_NUMBERED => None,
        3 => Some(format!(
            "{name}: migrations after {LAST_NUMBERED:03} are numbered by a YYYYMMDDHHMMSS timestamp"
        )),
        14 if (2026..=2100).contains(&value(0..4))
            && (1..=12).contains(&value(4..6))
            && (1..=31).contains(&value(6..8))
            && value(8..10) < 24
            && value(10..12) < 60
            && value(12..14) < 60 =>
        {
            None
        }
        _ => Some(format!("{name}: {number} isn't a YYYYMMDDHHMMSS timestamp")),
    }
}

enum Step {
    Sql(&'static str),
    Rust(fn(&Connection) -> Result<()>),
}

fn ordered(rust: &[RustMigration]) -> Vec<(i64, &'static str, Step)> {
    let mut all: Vec<(i64, &'static str, Step)> = MIGRATIONS
        .iter()
        .map(|m| (version(m.name), m.name, Step::Sql(m.sql)))
        .chain(
            rust.iter()
                .map(|m| (version(m.name), m.name, Step::Rust(m.run))),
        )
        .collect();
    all.sort_by_key(|(version, ..)| *version);
    assert!(
        all.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "two migrations share a version"
    );
    all
}

#[cfg(test)]
pub fn names(rust: &[RustMigration]) -> Vec<&'static str> {
    ordered(rust).into_iter().map(|(_, name, _)| name).collect()
}

#[cfg(test)]
pub fn versions(rust: &[RustMigration]) -> Vec<i64> {
    ordered(rust)
        .into_iter()
        .map(|(version, ..)| version)
        .collect()
}

macro_rules! migrations {
    ($($name:literal),* $(,)?) => {
        &[$(Migration {
            name: $name,
            sql: include_str!(concat!("../../migrations/", $name, ".sql")),
        }),*]
    };
}

const MIGRATIONS: &[Migration] = migrations![
    "001_initial",
    "002_sessions_findings_usage",
    "003_workspace_card_fields",
    "004_workspace_archive",
    "005_workspace_pr_url",
    "006_findings_sent_thread",
    "007_scratches",
    "008_thread_closed",
    "009_todos",
    "010_thread_model",
    "011_repo_single_instance",
    "012_week_plan",
    "013_todo_number",
    "014_drop_cursor",
    "015_one_thread_per_workspace",
    "016_drop_plan_mode",
    "017_thread_parent",
    "018_drop_acp_engines",
    "019_read_path_indexes",
    "020_thread_activity_index",
    "021_thread_effort",
    "022_thread_entities",
    "023_workspace_base_kind_thread_role",
    "025_snapshot_views_and_dead_data",
    "026_per_entity_state",
    "027_retire_scratch_threads",
    "028_no_model_summaries",
    "029_drop_pr_cache_synced_at",
    "031_no_dismissed_approvals",
    "032_closed_threads_retired",
    "033_workspace_setup_message",
    "034_bangs_in_shape",
    "035_findings_batch_message",
    "036_review_has_findings",
    "038_thread_started_by",
    "040_delete_when_merged",
    "041_usage_events",
    "042_repo_thumbnail",
    "043_workspace_merged_pr",
    // Numbered by timestamp from here on: see `LAST_NUMBERED`.
    "20261231120000_repo_copy_paths",
    "20270101053054_no_code_review",
    "20270101100000_scheduled_and_snoozes",
    "20270101194900_media_versions",
    "20270101202413_session_step_index",
    "20270101233324_thread_seq_reserved",
];

fn create_ledger(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            version INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )?;
    Ok(())
}

/// Applies every migration this database hasn't had, returning how many it applied.
pub fn run(conn: &Connection, rust: &[RustMigration]) -> Result<usize> {
    create_ledger(conn)?;

    // Table rebuilds (007) drop a parent table, which would cascade-delete its children while
    // foreign keys are on. The pragma is ignored inside a transaction, so set it out here.
    conn.pragma_update(None, "foreign_keys", false)?;
    let result = apply_pending(conn, rust);
    conn.pragma_update(None, "foreign_keys", true)?;
    result
}

fn apply_pending(conn: &Connection, rust: &[RustMigration]) -> Result<usize> {
    let mut applied = 0;
    for (version, name, step) in ordered(rust) {
        let recorded: Option<String> = conn
            .query_row(
                "SELECT name FROM schema_migrations WHERE version = ?1",
                [version],
                |row| row.get(0),
            )
            .optional()?;
        match recorded {
            Some(recorded) if recorded == name => continue,
            // Skipping it would leave this build on a schema it doesn't expect. It happens when
            // another branch's build, sharing the database, ran a migration with this version.
            Some(recorded) => {
                return Err(Error::Store(format!(
                    "migration {version} ran here as {recorded}, but this build's is {name}. \
                     Another build migrated this database; use a fresh one, or delete that \
                     row from schema_migrations if its changes are safe to run again."
                )));
            }
            None => {}
        }

        conn.execute_batch("BEGIN IMMEDIATE;")?;
        if let Err(error) = apply(conn, version, name, &step) {
            conn.execute_batch("ROLLBACK;").ok();
            return Err(error);
        }
        conn.execute_batch("COMMIT;")?;
        log::info!("applied migration {name}");
        applied += 1;
    }
    Ok(applied)
}

/// Logs how many rows fail their foreign keys, which only a migration (run with them off) can
/// leave behind. It reads every table, so it's for after one ran, not every launch.
pub fn check_foreign_keys(conn: &Connection) -> Result<()> {
    let broken: i64 =
        conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })?;
    if broken > 0 {
        log::warn!("{broken} rows fail foreign key checks after migrating");
    }
    Ok(())
}

fn apply(conn: &Connection, version: i64, name: &str, step: &Step) -> Result<()> {
    let applied = match step {
        Step::Sql(sql) => conn.execute_batch(sql).map_err(Error::from),
        Step::Rust(run) => run(conn),
    };
    applied.map_err(|error| Error::Store(format!("{name}: {error}")))?;
    conn.execute(
        "INSERT INTO schema_migrations (version, name) VALUES (?1, ?2)",
        rusqlite::params![version, name],
    )?;
    Ok(())
}

/// A database as the migrations before `version` left it, for testing the ones after.
#[cfg(test)]
pub fn migrated_before(conn: &Connection, version: i64) {
    create_ledger(conn).unwrap();
    for migration in MIGRATIONS
        .iter()
        .filter(|m| self::version(m.name) < version)
    {
        apply(
            conn,
            self::version(migration.name),
            migration.name,
            &Step::Sql(migration.sql),
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn migrated_before(version: i64) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        super::migrated_before(&conn, version);
        conn
    }

    fn apply_version(conn: &Connection, version: i64) {
        let migration = MIGRATIONS
            .iter()
            .find(|m| super::version(m.name) == version)
            .unwrap();
        apply(conn, version, migration.name, &Step::Sql(migration.sql)).unwrap();
    }

    fn names(conn: &Connection, kind: &str) -> Vec<String> {
        conn.prepare(
            "SELECT name FROM sqlite_master
             WHERE type = ?1 AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .unwrap()
        .query_map([kind], |row| row.get(0))
        .unwrap()
        .map(|name| name.unwrap())
        .collect()
    }

    fn columns(conn: &Connection, table: &str) -> Vec<String> {
        conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|name| name.unwrap())
            .collect()
    }

    #[test]
    fn every_migration_file_is_listed_in_order() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/migrations");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter_map(|name| name.strip_suffix(".sql").map(str::to_string))
            .collect();
        files.sort();
        let listed: Vec<&str> = MIGRATIONS.iter().map(|m| m.name).collect();
        assert_eq!(listed, files);
    }

    /// The foreign-key check reads every table, so a launch with nothing to migrate mustn't
    /// pay for it: the caller only checks when this says something ran.
    #[test]
    fn running_again_applies_nothing() {
        let conn = Connection::open_in_memory().unwrap();
        assert_eq!(run(&conn, &[]).unwrap(), MIGRATIONS.len());
        assert_eq!(run(&conn, &[]).unwrap(), 0);
        check_foreign_keys(&conn).unwrap();
    }

    #[test]
    fn a_rust_migration_runs_in_version_order_with_the_files() {
        fn saw_views(conn: &Connection) -> Result<()> {
            let views: i64 = conn.query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'view'",
                [],
                |row| row.get(0),
            )?;
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('views', ?1)",
                [views],
            )?;
            Ok(())
        }
        let rust = [RustMigration {
            name: "024_check",
            run: saw_views,
        }];
        let conn = migrated_before(24);
        run(&conn, &rust).unwrap();
        run(&conn, &rust).unwrap();

        let views: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'views'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(views, "0", "ran before 025 made the views");
        let ledger: Vec<i64> = conn
            .prepare("SELECT version FROM schema_migrations WHERE version >= 23 ORDER BY rowid")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|version| version.unwrap())
            .collect();
        assert_eq!(ledger[..3], [23, 24, 25]);
    }

    #[test]
    fn applies_every_migration_once() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn, &[]).unwrap();
        run(&conn, &[]).unwrap();

        let applied: i64 = conn
            .query_row("SELECT COUNT(*) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(applied as usize, MIGRATIONS.len());
    }

    #[test]
    fn later_migrations_are_numbered_by_a_real_timestamp() {
        for good in [
            "001_initial",
            "043_workspace_merged_pr",
            "20261231120000_repo_copy_paths",
        ] {
            assert_eq!(misnamed(good), None, "{good}");
        }
        for bad in [
            "044_next_in_line",
            "20261331120000_no_such_month",
            "1767182400_unix_seconds",
            "20261231120000_",
            "20261231120000",
        ] {
            assert!(misnamed(bad).is_some(), "{bad}");
        }
        assert_eq!(version("20261231120000_repo_copy_paths"), 20261231120000);
    }

    fn noted(conn: &Connection) -> Result<()> {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES ('noted', 'yes')",
            [],
        )?;
        Ok(())
    }

    /// Bug: a database records only that a version ran, so one another branch's build ran under
    /// the same version was skipped, leaving this build on a schema it didn't expect.
    #[test]
    fn a_version_that_ran_under_another_name_stops_the_app_rather_than_being_skipped() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn, &[]).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (20990101000000, '20990101000000_theirs')",
            [],
        )
        .unwrap();
        let ours = [RustMigration {
            name: "20990101000000_ours",
            run: noted,
        }];

        let error = run(&conn, &ours).unwrap_err().to_string();
        assert!(error.contains("20990101000000_theirs"), "{error}");
        let noted: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'noted'",
                [],
                |row| row.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(noted, None);
    }

    /// A branch's migration can merge after a newer one has already run; it still runs.
    #[test]
    fn a_migration_older_than_the_newest_that_ran_still_runs() {
        let conn = Connection::open_in_memory().unwrap();
        run(&conn, &[]).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations (version, name) VALUES (20990601000000, '20990601000000_newer')",
            [],
        )
        .unwrap();
        let older = [RustMigration {
            name: "20990101000000_older",
            run: noted,
        }];
        run(&conn, &older).unwrap();
        let noted: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'noted'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(noted, "yes");
    }

    #[test]
    fn scratches_migration_keeps_thread_history() {
        let conn = migrated_before(7);
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        conn.execute_batch(
            "INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status)
                VALUES ('w', 'r', 'W', 'b', '/tmp/w', 'idle');
             INSERT INTO threads (id, workspace_id, title, engine, status, used_tokens)
                VALUES ('t', 'w', 'Lead', 'claude', 'idle', 42);
             INSERT INTO thread_events (thread_id, seq, kind, payload) VALUES ('t', 1, 'message', '{}');
             INSERT INTO approvals (id, thread_id, status, tool, payload)
                VALUES ('a', 't', 'pending', 'Edit', '{}');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let events: i64 = conn
            .query_row("SELECT COUNT(*) FROM thread_events", [], |row| row.get(0))
            .unwrap();
        let approvals: i64 = conn
            .query_row("SELECT COUNT(*) FROM approvals", [], |row| row.get(0))
            .unwrap();
        let tokens: i64 = conn
            .query_row(
                "SELECT used_tokens FROM threads WHERE id = 't'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!((events, approvals, tokens), (1, 1, 42));

        // Scratch threads have no workspace row.
        conn.execute(
            "INSERT INTO threads (id, workspace_id, title, engine, status)
             VALUES ('s', 'scratch-1', 'Scratch', 'claude', 'idle')",
            [],
        )
        .unwrap();
        // Child rows still cascade with their thread.
        conn.execute("DELETE FROM threads WHERE id = 't'", [])
            .unwrap();
        let events: i64 = conn
            .query_row("SELECT COUNT(*) FROM thread_events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(events, 0);
    }

    #[test]
    fn one_thread_stays_live_per_workspace() {
        let conn = migrated_before(15);
        // `lead` was created first, but `helper` spoke last, so `helper` carries on.
        conn.execute_batch(
            "INSERT INTO threads (id, workspace_id, title, engine, status) VALUES
                ('lead', 'w', 'Lead', 'claude', 'waiting'),
                ('helper', 'w', 'Agent 2', 'claude', 'idle'),
                ('quiet', 'w', 'Agent 3', 'claude', 'idle'),
                ('solo', 'w2', 'Lead', 'claude', 'idle'),
                ('scratch', 's', 'Scratch', 'claude', 'idle');
             INSERT INTO scratches (id, repo_id, title, thread_id)
                VALUES ('s', 'r', 'A question', 'scratch');
             INSERT INTO thread_events (thread_id, seq, kind, payload) VALUES
                ('lead', 1, 'message', '{}'),
                ('helper', 1, 'message', '{}');
             INSERT INTO approvals (id, thread_id, status, tool, payload)
                VALUES ('a', 'lead', 'pending', 'bash', '{}');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let retired = |id: &str| -> bool {
            conn.query_row("SELECT retired FROM threads WHERE id = ?1", [id], |row| {
                row.get::<_, i64>(0)
            })
            .unwrap()
                != 0
        };
        assert!(retired("lead"));
        assert!(!retired("helper"));
        assert!(retired("quiet"));
        assert!(!retired("solo"));
        assert!(retired("scratch"));
        let approval: String = conn
            .query_row("SELECT status FROM approvals WHERE id = 'a'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(approval, "denied");
    }

    #[test]
    fn cursor_threads_become_claude_threads() {
        let conn = migrated_before(14);
        conn.execute_batch(
            "INSERT INTO threads (id, workspace_id, title, engine, session_id, status, model)
                VALUES ('c', 'w', 'Lead', 'cursor', 'cursor-sess', 'idle', 'gpt-5'),
                       ('k', 'w', 'Lead', 'claude', 'claude-sess', 'idle', 'opus');
             INSERT INTO settings (key, value) VALUES ('defaultEngine', 'cursor');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let thread = |id: &str| -> (String, Option<String>, Option<String>) {
            conn.query_row(
                "SELECT engine, session_id, model FROM threads WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(thread("c"), ("claude".into(), None, None));
        assert_eq!(
            thread("k"),
            (
                "claude".into(),
                Some("claude-sess".into()),
                Some("opus".into())
            )
        );
        let default: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'defaultEngine'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(default, "claude");
    }

    #[test]
    fn codex_and_gemini_threads_become_claude_threads() {
        let conn = migrated_before(18);
        conn.execute_batch(
            "INSERT INTO threads (id, workspace_id, title, engine, session_id, status, model)
                VALUES ('x', 'w', 'Lead', 'codex', 'acp-sess', 'idle', 'gpt-5'),
                       ('g', 'w', 'Lead', 'Gemini', 'acp-sess', 'idle', 'flash'),
                       ('k', 'w', 'Lead', 'claude', 'claude-sess', 'idle', 'opus');
             INSERT INTO settings (key, value) VALUES ('defaultEngine', 'gemini');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let thread = |id: &str| -> (String, Option<String>, Option<String>) {
            conn.query_row(
                "SELECT engine, session_id, model FROM threads WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(thread("x"), ("claude".into(), None, None));
        assert_eq!(thread("g"), ("claude".into(), None, None));
        assert_eq!(
            thread("k"),
            (
                "claude".into(),
                Some("claude-sess".into()),
                Some("opus".into())
            )
        );
        let default: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'defaultEngine'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(default, "claude");
    }

    #[test]
    fn workspaces_get_a_base_and_kind_and_threads_a_role() {
        let conn = migrated_before(23);
        conn.execute_batch(
            "INSERT INTO repos (id, path, name, default_branch) VALUES
                ('dev', '/tmp/dev', 'dev', 'develop'),
                ('plain', '/tmp/plain', 'plain', NULL);
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status, kind) VALUES
                ('lead', 'dev', 'Lead work', 'feat/x', '/tmp/x', 'waiting', NULL),
                ('review', 'dev', 'PR #2 Review', 'pr-2', '/tmp/pr', 'idle', 'review'),
                ('other', 'plain', 'Other', 'feat/y', '/tmp/y', 'ready', NULL);
             INSERT INTO threads (id, workspace_id, title, engine, status) VALUES
                ('l', 'lead', 'Lead', 'claude', 'waiting'),
                ('r', 'review', 'Reviewer', 'claude', 'idle'),
                ('h', 'other', 'Agent 2', 'claude', 'idle');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let workspace = |id: &str| -> (String, String, String) {
            conn.query_row(
                "SELECT base, kind, status FROM workspaces WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(
            workspace("lead"),
            ("develop".into(), "lead".into(), "idle".into())
        );
        assert_eq!(
            workspace("review"),
            ("develop".into(), "lead".into(), "idle".into()),
            "the code review migration made review workspaces Lead ones"
        );
        assert_eq!(
            workspace("other"),
            ("main".into(), "lead".into(), "ready".into())
        );
        let thread = |id: &str| -> (Option<String>, String, String) {
            conn.query_row(
                "SELECT role, title, status FROM threads WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap()
        };
        assert_eq!(
            thread("l"),
            (Some("lead".into()), "Lead".into(), "idle".into())
        );
        assert_eq!(thread("r").0.as_deref(), Some("lead"));
        assert_eq!(thread("h"), (None, "Agent 2".into(), "idle".into()));
    }

    #[test]
    fn dead_tables_and_columns_go_and_the_views_list_what_shows() {
        let conn = migrated_before(25);
        conn.execute_batch(
            "INSERT INTO todos (id, title) VALUES ('t', 'old');
             INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status, modified_files)
                VALUES ('live', 'r', 'Live', 'a', '/tmp/a', 'idle', 3),
                       ('gone', 'r', 'Gone', 'b', '/tmp/b', 'idle', 0);
             UPDATE workspaces SET archived_at = datetime('now') WHERE id = 'gone';
             INSERT INTO threads (id, workspace_id, title, engine, status, transcript_readonly) VALUES
                ('open', 'live', 'Lead', 'claude', 'idle', 1),
                ('closed', 'live', 'Agent 2', 'claude', 'idle', 0),
                ('archived', 'gone', 'Lead', 'claude', 'idle', 0),
                ('scratch', 's', 'Scratch', 'claude', 'idle', 0);
             UPDATE threads SET closed_at = datetime('now') WHERE id = 'closed';
             INSERT INTO scratches (id, repo_id, title, thread_id) VALUES ('s', 'r', 'Q', 'scratch');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        assert!(!names(&conn, "table").contains(&"todos".to_string()));
        assert!(!columns(&conn, "workspaces").contains(&"modified_files".to_string()));
        assert!(!columns(&conn, "threads").contains(&"transcript_readonly".to_string()));
        let ids = |sql: &str| -> Vec<String> {
            conn.prepare(sql)
                .unwrap()
                .query_map([], |row| row.get(0))
                .unwrap()
                .map(|id| id.unwrap())
                .collect()
        };
        assert_eq!(ids("SELECT id FROM live_workspaces"), ["live"]);
        assert_eq!(
            ids("SELECT id FROM visible_threads ORDER BY position"),
            ["open", "scratch"]
        );
    }

    #[test]
    fn a_closed_thread_is_retired() {
        let conn = migrated_before(32);
        conn.execute_batch(
            "INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status)
                VALUES ('w', 'r', 'W', 'a', '/tmp/a', 'idle');
             INSERT INTO threads (id, workspace_id, title, engine, status, role) VALUES
                ('open', 'w', 'Lead', 'claude', 'idle', 'lead'),
                ('closed', 'w', 'Lead', 'claude', 'running', 'lead');
             UPDATE threads SET closed_at = datetime('now') WHERE id = 'closed';",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let row = |id: &str| -> (bool, String) {
            conn.query_row(
                "SELECT retired, status FROM threads WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(row("open"), (false, "idle".into()));
        assert_eq!(row("closed"), (true, "idle".into()));
    }

    #[test]
    fn per_entity_settings_move_to_their_rows() {
        let conn = migrated_before(26);
        conn.execute_batch(
            "INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status) VALUES
                ('own', 'r', 'Own', 'a', '/tmp/a', 'idle'),
                ('plain', 'r', 'Plain', 'b', '/tmp/b', 'idle');
             INSERT INTO threads (id, workspace_id, title, engine, status) VALUES
                ('t', 'own', 'Lead', 'claude', 'idle');
             INSERT INTO settings (key, value) VALUES
                ('workspace:own/runCommand', ' pnpm dev --port 4000 '),
                ('workspace:plain/runCommand', '  '),
                ('review:own/status', 'ready'),
                ('review:own/author', '@ana'),
                ('review:own/submitted', 'true'),
                ('review:gone/status', 'running'),
                ('findings-batch:t', '[\"f1\",\"f2\"]'),
                ('reduceMotion', 'true');",
        )
        .unwrap();

        apply_version(&conn, 26);

        let run_command = |id: &str| -> Option<String> {
            conn.query_row(
                "SELECT run_command FROM workspaces WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(run_command("own").as_deref(), Some("pnpm dev --port 4000"));
        assert_eq!(run_command("plain"), None);
        let review: (String, String, bool) = conn
            .query_row(
                "SELECT status, author, submitted FROM review_state WHERE workspace_id = 'own'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        assert_eq!(review, ("ready".into(), "@ana".into(), true));
        let reviews: i64 = conn
            .query_row("SELECT COUNT(*) FROM review_state", [], |row| row.get(0))
            .unwrap();
        assert_eq!(reviews, 1, "a review of a workspace that's gone isn't kept");
        let batch: String = conn
            .query_row(
                "SELECT findings_batch FROM threads WHERE id = 't'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(batch, r#"["f1","f2"]"#);
        let keys: Vec<String> = conn
            .prepare("SELECT key FROM settings")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|key| key.unwrap())
            .collect();
        assert_eq!(keys, ["reduceMotion"]);
    }

    #[test]
    fn every_scratch_thread_is_read_only() {
        let conn = migrated_before(27);
        conn.execute_batch(
            "INSERT INTO threads (id, workspace_id, title, engine, status) VALUES
                ('late', 's', 'Scratch', 'claude', 'running'),
                ('lead', 'w', 'Lead', 'claude', 'running');
             INSERT INTO scratches (id, repo_id, title, thread_id)
                VALUES ('s', 'r', 'A question', 'late');
             INSERT INTO approvals (id, thread_id, status, tool, payload) VALUES
                ('a', 'late', 'pending', 'bash', '{}'),
                ('b', 'lead', 'pending', 'bash', '{}');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let thread = |id: &str| -> (bool, String) {
            conn.query_row(
                "SELECT retired, status FROM threads WHERE id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(thread("late"), (true, "idle".into()));
        assert_eq!(thread("lead"), (false, "running".into()));
        let approval = |id: &str| -> String {
            conn.query_row("SELECT status FROM approvals WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .unwrap()
        };
        assert_eq!(
            (approval("a"), approval("b")),
            ("denied".into(), "pending".into())
        );
    }

    #[test]
    fn a_dismissed_approval_is_stored_as_denied() {
        let conn = migrated_before(31);
        conn.execute_batch(
            "INSERT INTO threads (id, workspace_id, title, engine, status)
                VALUES ('t', 'w', 'Lead', 'claude', 'idle');
             INSERT INTO approvals (id, thread_id, status, tool, payload) VALUES
                ('a', 't', 'dismissed', 'bash', '{}'),
                ('b', 't', 'approved', 'bash', '{}');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let statuses: Vec<String> = conn
            .prepare("SELECT status FROM approvals ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|status| status.unwrap())
            .collect();
        assert_eq!(statuses, ["denied", "approved"]);
    }

    #[test]
    fn no_column_says_a_model_wrote_a_summary_and_old_lead_intros_stop_claiming_nothing_changed() {
        let conn = migrated_before(28);
        conn.execute_batch(
            "INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, base, worktree_path, status, kind, summary)
             VALUES
                ('lead', 'r', 'Login', 'a', 'main', '/tmp/a', 'idle', 'lead',
                 'Just started on “Login”, branched from main. Claude Code is reading the repo to find where the change belongs; no files have been touched yet.'),
                ('kept', 'r', 'Kept', 'b', 'main', '/tmp/b', 'idle', 'lead', 'Adds OAuth.'),
                ('pr', 'r', 'PR #7 Review', 'c', 'main', '/tmp/c', 'running', 'review', NULL),
                ('done', 'r', 'PR #8 Review', 'd', 'main', '/tmp/d', 'idle', 'review', NULL);
             INSERT INTO review_state (workspace_id, status, author) VALUES
                ('lead', 'ready', '@ana'),
                ('done', 'ready', 'you');",
        )
        .unwrap();

        apply_version(&conn, 28);

        assert!(!columns(&conn, "workspaces").contains(&"summary_source".to_string()));
        assert!(!columns(&conn, "review_state").contains(&"author".to_string()));
        let summary = |id: &str| -> String {
            conn.query_row(
                "SELECT summary FROM workspaces WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(summary("lead"), "Started “Login” on a branch from main.");
        assert_eq!(summary("kept"), "Adds OAuth.");
        let ids: Vec<String> = conn
            .prepare("SELECT id FROM live_workspaces ORDER BY position")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|id| id.unwrap())
            .collect();
        assert_eq!(ids, ["lead", "kept", "pr", "done"], "the view still reads");
        let status = |id: &str| -> String {
            conn.query_row(
                "SELECT status FROM review_state WHERE workspace_id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(status("pr"), "running", "an open PR review is running");
        assert_eq!(status("done"), "ready");
    }

    #[test]
    fn a_cached_pull_request_keeps_its_row_without_a_sync_time() {
        let conn = migrated_before(29);
        conn.execute_batch(
            "INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO pr_cache (id, repo_id, number, title, payload)
             VALUES ('o/r#1', 'r', 1, 'One', '{}');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        assert!(!columns(&conn, "pr_cache").contains(&"synced_at".to_string()));
        let title: String = conn
            .query_row("SELECT title FROM pr_cache WHERE id = 'o/r#1'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(title, "One");
    }

    #[test]
    fn a_workspace_keeps_the_message_its_own_thread_was_started_with() {
        let conn = migrated_before(33);
        conn.execute_batch(
            r#"INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status)
                VALUES ('w', 'r', 'W', 'b', '/tmp/w', 'provisioningFailed'),
                       ('quiet', 'r', 'Q', 'q', '/tmp/q', 'idle');
             INSERT INTO threads (id, workspace_id, title, engine, status, role)
                VALUES ('lead', 'w', 'Lead', 'claude', 'idle', 'lead'),
                       ('child', 'w', 'Helper', 'claude', 'idle', NULL),
                       ('q', 'quiet', 'Lead', 'claude', 'idle', 'lead');
             INSERT INTO thread_events (thread_id, seq, kind, payload) VALUES
                ('child', 1, 'message', '{"type":"messageChunk","role":"user","text":"not this"}'),
                ('lead', 1, 'session', '{"type":"sessionStarted"}'),
                ('lead', 2, 'message', '{"type":"messageChunk","role":"user","text":"Fix login"}'),
                ('lead', 3, 'message', '{"type":"messageChunk","role":"user","text":"later"}');"#,
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let message = |id: &str| -> Option<String> {
            conn.query_row(
                "SELECT setup_message FROM workspaces WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert_eq!(message("w").as_deref(), Some("Fix login"));
        assert_eq!(message("quiet"), None);
    }

    #[test]
    fn code_reviews_data_goes_and_its_workspaces_stay_as_leads() {
        let conn = migrated_before(20270101053054);
        conn.execute_batch(
            "INSERT INTO repos (id, path, name) VALUES ('r', '/tmp/r', 'r');
             INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status, kind)
                VALUES ('pr', 'r', 'PR #7 Review', 'cormux/pr-7', '/tmp/pr', 'idle', 'review'),
                       ('lead', 'r', 'Login', 'feat', '/tmp/l', 'idle', 'lead');
             INSERT INTO threads (id, workspace_id, title, engine, status, role, findings_batch)
                VALUES ('rt', 'pr', 'Reviewer', 'claude', 'idle', 'reviewer', NULL),
                       ('lt', 'lead', 'Lead', 'claude', 'idle', 'lead', '{\"ids\":[\"f1\"],\"messageSeq\":1}');
             INSERT INTO review_state (workspace_id, status) VALUES ('pr', 'ready');
             INSERT INTO findings (id, workspace_id, severity, title, explanation, status)
                VALUES ('f1', 'pr', 'nit', 'A', 'x', 'open');
             INSERT INTO settings (key, value) VALUES
                ('notifyReviewFinished', 'false'), ('reduceMotion', 'true');",
        )
        .unwrap();

        run(&conn, &[]).unwrap();

        let tables = names(&conn, "table");
        assert!(!tables.contains(&"findings".to_string()));
        assert!(!tables.contains(&"review_state".to_string()));
        assert!(!columns(&conn, "threads").contains(&"findings_batch".to_string()));
        let kind: String = conn
            .query_row("SELECT kind FROM workspaces WHERE id = 'pr'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(kind, "lead");
        let role: String = conn
            .query_row("SELECT role FROM threads WHERE id = 'rt'", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(role, "lead");
        let threads: i64 = conn
            .query_row("SELECT COUNT(*) FROM visible_threads", [], |row| row.get(0))
            .unwrap();
        assert_eq!(threads, 2, "the view still reads");
        let settings: Vec<String> = conn
            .prepare("SELECT key FROM settings ORDER BY key")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(|key| key.unwrap())
            .collect();
        assert_eq!(settings, ["reduceMotion"]);
    }
}
