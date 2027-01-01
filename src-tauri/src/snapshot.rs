//! What the webview loads in one go: each feature's rows, read together, plus the live state
//! only memory holds.

use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::State;

use crate::app::WorkspaceAppRuntime;
use crate::approvals::ApprovalRow;
use crate::entities::EntityRow;
use crate::error::Result;
use crate::findings::FindingRow;
use crate::github::PrRow;
use crate::harness_config::{RepoRunCommand, WorkspaceRunCommand};
use crate::metrics::MemorySample;
use crate::review::ReviewRow;
use crate::scratch::ScratchRow;
use crate::settings::Settings;
use crate::state::AppState;
use crate::store::types::{RepoRecord, ThreadRow, WorkspaceRow};
use crate::transcript::ThreadActivityRow;
use crate::workspace_git::WorkspaceGitRuntime;
use crate::workspaces::WorkspaceRecord;

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSnapshot {
    pub reviews: Vec<ReviewRow>,
    pub repos: Vec<RepoRecord>,
    pub workspaces: Vec<WorkspaceRow>,
    pub threads: Vec<ThreadRow>,
    /// Newest first.
    pub scratches: Vec<ScratchRow>,
    /// When each thread last moved; threads that never have are left out.
    pub thread_activity: Vec<ThreadActivityRow>,
    pub approvals: Vec<ApprovalRow>,
    pub findings: Vec<FindingRow>,
    /// The open threads' attached entities, oldest first.
    pub entities: Vec<EntityRow>,
    pub pull_requests: Vec<PrRow>,
    /// The threads to delete once their branch's pull request is merged.
    pub delete_when_merged: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub version: u64,
    pub settings: Settings,
    pub persisted: PersistedSnapshot,
    /// Every live workspace, in the order they were created.
    pub workspaces: Vec<WorkspaceRecord>,
    pub workspace_git: Vec<WorkspaceGitRuntime>,
    pub memory: Option<MemorySample>,
    /// True when the last PR sync was signed in to `gh`, or, before one has run, when an earlier
    /// sync's time is stored.
    pub github_auth_configured: bool,
    /// True when a ClickUp API key is saved. Every ClickUp surface hides without one.
    pub clickup_configured: bool,
    pub workspace_apps: Vec<WorkspaceAppRuntime>,
    /// The runner a phone connects to: whether it is listening, where, and who is paired.
    pub remote: crate::remote::RemoteStatus,
    /// Each repo's run command (its own, else its committed config's), for repos with one.
    pub repo_run_commands: Vec<RepoRunCommand>,
    /// Each repo's committed setup, which runs where Settings leaves its own blank.
    pub repo_committed_setups: Vec<crate::harness_config::RepoCommittedSetup>,
    /// What Run starts in each live workspace (its own, else its repo's), for those with one.
    pub workspace_run_commands: Vec<WorkspaceRunCommand>,
    /// Repos Remove would refuse now, and why.
    pub repo_removal_blocks: Vec<crate::repos::RepoRemovalBlock>,
    /// The file each repo with a thumbnail shows, for the webview's asset protocol.
    pub repo_thumbnails: Vec<crate::repos::thumbnail::RepoThumbnail>,
    /// Workspaces whose branch can't be switched now, and why.
    pub workspace_branch_locks: Vec<crate::workspaces::WorkspaceBranchLock>,
    /// Workspaces whose branch can't be reviewed now, and why.
    pub workspace_review_blocks: Vec<crate::review::WorkspaceReviewBlock>,
    /// Workspaces whose app Run can't start now, and why.
    pub workspace_run_blocks: Vec<crate::app::WorkspaceRunBlock>,
    /// Workspaces whose branch can't open a pull request now, and why.
    pub workspace_create_pr_blocks: Vec<crate::github::WorkspaceCreatePrBlock>,
    /// Each live workspace's own thread, for those with one.
    pub workspace_own_threads: Vec<WorkspaceOwnThread>,
    /// The live workspaces that need the user, by `workspaces::needs_attention`.
    pub workspaces_needing_attention: Vec<String>,
    /// How many approvals wait on the user in each live workspace, for those with any.
    pub workspace_pending_approvals: Vec<WorkspacePendingApprovals>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacePendingApprovals {
    pub workspace_id: String,
    pub count: u32,
}

/// The pending approvals in `persisted`, counted by the workspace of the thread asking.
fn pending_approvals(persisted: &PersistedSnapshot) -> Vec<WorkspacePendingApprovals> {
    let mut counts: Vec<WorkspacePendingApprovals> = Vec::new();
    for approval in &persisted.approvals {
        if approval.status != crate::model::ApprovalStatus::Pending {
            continue;
        }
        let Some(thread) = persisted
            .threads
            .iter()
            .find(|thread| thread.id == approval.thread_id)
        else {
            continue;
        };
        match counts
            .iter_mut()
            .find(|row| row.workspace_id == thread.workspace_id)
        {
            Some(row) => row.count += 1,
            None => counts.push(WorkspacePendingApprovals {
                workspace_id: thread.workspace_id.clone(),
                count: 1,
            }),
        }
    }
    counts
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceOwnThread {
    pub workspace_id: String,
    pub thread_id: String,
}

fn own_threads(own: &[&ThreadRow]) -> Vec<WorkspaceOwnThread> {
    own.iter()
        .map(|thread| WorkspaceOwnThread {
            workspace_id: thread.workspace_id.clone(),
            thread_id: thread.id.clone(),
        })
        .collect()
}

fn needing_attention(
    workspaces: &[WorkspaceRecord],
    persisted: &PersistedSnapshot,
    own: &[WorkspaceOwnThread],
    pending: &[WorkspacePendingApprovals],
) -> Vec<String> {
    let status_of = |thread_id: &str| {
        persisted
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .map(|thread| thread.status)
    };
    workspaces
        .iter()
        .filter(|workspace| {
            let own_status = own
                .iter()
                .find(|own| own.workspace_id == workspace.id)
                .and_then(|own| status_of(&own.thread_id));
            let waiting = pending
                .iter()
                .find(|row| row.workspace_id == workspace.id)
                .map_or(0, |row| row.count as usize);
            crate::workspaces::needs_attention(workspace, own_status, waiting)
        })
        .map(|workspace| workspace.id.clone())
        .collect()
}

fn persisted(store: &crate::store::Store) -> Result<PersistedSnapshot> {
    store.read_consistent(|conn| {
        Ok(PersistedSnapshot {
            reviews: crate::review::live_in(conn)?,
            repos: crate::store::repos_in(conn)?,
            workspaces: crate::store::live_workspaces_in(conn)?,
            threads: crate::store::workspace_threads_in(conn)?,
            scratches: crate::scratch::all(conn)?,
            thread_activity: crate::transcript::activity_in(conn)?,
            approvals: crate::approvals::visible_in(conn)?,
            findings: crate::findings::live_in(conn)?,
            entities: crate::entities::visible(conn)?,
            pull_requests: crate::github::pull_requests_in(conn)?,
            delete_when_merged: crate::merge_cleanup::live_in(conn)?,
        })
    })
}

#[tauri::command]
#[specta::specta]
pub async fn get_snapshot(state: State<'_, AppState>) -> Result<Snapshot> {
    build(&state).await
}

/// The snapshot as it stands now, for the webview and for a paired phone alike.
pub async fn build(state: &AppState) -> Result<Snapshot> {
    let (settings, persisted) = state
        .store
        .blocking(|store| Ok((Settings::read(store)?, persisted(store)?)))
        .await?;
    let workspaces = state
        .workspaces
        .records_for(&persisted.workspaces, &persisted.repos)
        .await;
    let workspace_ids: Vec<String> = workspaces.iter().map(|row| row.id.clone()).collect();
    let workspace_git = state.workspace_git.snapshot(&workspace_ids).await;
    let repo_run_commands = crate::harness_config::repo_run_commands(&persisted.repos);
    let repo_committed_setups = crate::harness_config::committed_setups(&persisted.repos);
    let repo_removal_blocks = crate::repos::removal_blocks(&persisted.repos, &persisted.workspaces);
    let repo_thumbnails = crate::repos::thumbnail::paths(&state.data_dir.media(), &persisted.repos);
    let workspace_run_commands =
        crate::harness_config::workspace_run_commands(&persisted.workspaces, &repo_run_commands);
    let workspace_branch_locks = crate::workspaces::branch_locks(&workspaces, &persisted.threads);
    let own = crate::store::types::own_threads(&persisted.threads);
    let workspace_review_blocks = crate::review::review_blocks(&workspaces, &own);
    let workspace_own_threads = own_threads(&own);
    let workspace_run_blocks = crate::app::run_blocks(&workspaces, &workspace_run_commands);
    let workspace_create_pr_blocks =
        crate::github::create_pr_blocks(&persisted.workspaces, &persisted.pull_requests, |row| {
            state.stacks.pr(&row.id, &row.branch)
        });
    let workspace_pending_approvals = pending_approvals(&persisted);
    let workspaces_needing_attention = needing_attention(
        &workspaces,
        &persisted,
        &workspace_own_threads,
        &workspace_pending_approvals,
    );

    let remote = state.remote.status(&settings);
    Ok(Snapshot {
        version: state.out.version(),
        settings,
        persisted,
        workspaces,
        workspace_git,
        memory: state.metrics.latest(),
        github_auth_configured: state.pr_sync.auth_configured(state),
        clickup_configured: state.clickup.is_configured(),
        workspace_apps: state.apps.snapshot(),
        remote,
        repo_run_commands,
        repo_committed_setups,
        workspace_run_commands,
        repo_removal_blocks,
        repo_thumbnails,
        workspace_branch_locks,
        workspace_review_blocks,
        workspace_run_blocks,
        workspace_create_pr_blocks,
        workspace_own_threads,
        workspaces_needing_attention,
        workspace_pending_approvals,
    })
}

#[cfg(test)]
pub fn read(store: &crate::store::Store) -> PersistedSnapshot {
    persisted(store).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::findings::FindingRow;
    use crate::model::{ApprovalPayload, ThreadStatus, WorkspaceLifecycle};
    use crate::store::Store;

    /// Bug: `Store::own_thread` took the first thread with a role that wasn't closed, so a
    /// workspace's older, retired Reviewer was the one review was refused or started for, while
    /// the snapshot's review block and the webview went by the live Lead.
    #[tokio::test]
    async fn a_workspace_has_one_own_thread_whoever_asks() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Ready);
        let old = crate::store::types::ThreadRow {
            retired: true,
            ..store.seed_thread("old", "w1", ThreadStatus::Running)
        };
        store.upsert_thread(&old).unwrap();
        store.seed_thread("lead", "w1", ThreadStatus::Idle);
        let mut child = crate::store::fixtures::thread("child", "w1", ThreadStatus::Idle);
        child.role = None;
        store.upsert_thread(&child).unwrap();

        let threads = read(&store).threads;
        let own_rows = crate::store::types::own_threads(&threads);
        let own: Vec<_> = own_threads(&own_rows)
            .into_iter()
            .map(|own| (own.workspace_id, own.thread_id))
            .collect();
        assert_eq!(own, [("w1".to_string(), "lead".to_string())]);
        assert_eq!(store.own_thread("w1").unwrap().unwrap().id, "lead");
        let records = crate::workspaces::Workspaces::new(store.clone())
            .live()
            .await
            .unwrap();
        assert!(crate::review::review_blocks(&records, &own_rows).is_empty());
    }

    #[tokio::test]
    async fn a_working_workspace_needs_you_once_any_of_its_threads_waits_on_an_approval() {
        let store = Store::in_memory().unwrap();
        for id in ["asks", "busy"] {
            store.seed_workspace(id, WorkspaceLifecycle::Running);
            store.seed_thread(&format!("{id}-lead"), id, ThreadStatus::Running);
        }
        let mut child = crate::store::fixtures::thread("child", "asks", ThreadStatus::Running);
        child.role = None;
        store.upsert_thread(&child).unwrap();
        store
            .insert_pending_approval("a1", "child", "edit", &ApprovalPayload::titled("Edit"))
            .unwrap();

        let persisted = read(&store);
        let records = crate::workspaces::Workspaces::new(store.clone())
            .live()
            .await
            .unwrap();
        let own = own_threads(&crate::store::types::own_threads(&persisted.threads));

        let pending = pending_approvals(&persisted);

        let counts: Vec<_> = pending
            .iter()
            .map(|row| (row.workspace_id.as_str(), row.count))
            .collect();
        assert_eq!(counts, [("asks", 1)]);
        assert_eq!(
            needing_attention(&records, &persisted, &own, &pending),
            ["asks"]
        );
    }

    #[test]
    fn lists_what_the_live_workspaces_and_visible_threads_hold() {
        let store = Store::in_memory().unwrap();
        store.seed_workspace("w1", WorkspaceLifecycle::Ready);
        store
            .set_review_status("w1", crate::review::ReviewStatus::Ready)
            .unwrap();
        store.seed_thread("t1", "w1", ThreadStatus::Idle);
        store.seed_workspace("gone", WorkspaceLifecycle::Idle);
        store.seed_thread("t2", "gone", ThreadStatus::Idle);
        for thread in ["t1", "t2"] {
            store
                .append_event(thread, "message", "{\"role\":\"user\",\"text\":\"hi\"}")
                .unwrap();
            store
                .insert_pending_approval(
                    &format!("a-{thread}"),
                    thread,
                    "edit",
                    &ApprovalPayload::titled("Edit"),
                )
                .unwrap();
            store.attach_entity(thread, "PR", "https://x").unwrap();
        }
        store
            .upsert_finding(&FindingRow {
                id: "f1".into(),
                workspace_id: "w1".into(),
                severity: crate::findings::FindingSeverity::Blocking,
                title: "Leak".into(),
                file: Some("a.ts".into()),
                line: Some(10),
                explanation: "secret".into(),
                status: crate::findings::FindingStatus::Open,
                commit_sha: None,
                sent_to_thread_id: None,
            })
            .unwrap();
        store.archive_workspace("gone").unwrap();

        let snap = read(&store);
        assert_eq!(snap.reviews.len(), 1);
        assert_eq!(
            snap.reviews[0].status,
            Some(crate::review::ReviewStatus::Ready)
        );
        assert_eq!(snap.repos[0].id, "r1");
        let ids = |rows: Vec<String>| rows;
        assert_eq!(
            ids(snap.workspaces.iter().map(|w| w.id.clone()).collect()),
            ["w1"]
        );
        assert_eq!(
            ids(snap.threads.iter().map(|t| t.id.clone()).collect()),
            ["t1"]
        );
        assert_eq!(
            ids(snap.approvals.iter().map(|a| a.id.clone()).collect()),
            ["a-t1"]
        );
        assert_eq!(
            ids(snap.entities.iter().map(|e| e.thread_id.clone()).collect()),
            ["t1"]
        );
        assert_eq!(
            ids(snap
                .thread_activity
                .iter()
                .map(|a| a.thread_id.clone())
                .collect()),
            ["t1"]
        );
        assert_eq!(snap.findings[0].title, "Leak");
    }

    /// `cargo test --lib snapshot_timing -- --ignored --nocapture`: snapshot and paging cost on
    /// a store the size of a busy week (50 threads × 5,000 events, one thread mid-turn).
    #[test]
    #[ignore = "benchmark; prints timings"]
    fn snapshot_timing() {
        use std::time::Instant;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("bench.db"), &[]).unwrap();
        store
            .with_conn(|conn| {
                conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
                let tx = conn.unchecked_transaction()?;
                for t in 0..50 {
                    let id = format!("t{t}");
                    tx.execute(
                        "INSERT INTO workspaces (id, repo_id, name, branch, worktree_path, status)
                         VALUES (?1, 'r', ?1, ?1, '/tmp', 'idle')",
                        [&id],
                    )?;
                    tx.execute(
                        "INSERT INTO threads (id, workspace_id, title, engine, status)
                         VALUES (?1, ?1, 'Lead', 'claude', 'idle')",
                        [&id],
                    )?;
                    let mut stmt = tx.prepare_cached(
                        "INSERT INTO thread_events (thread_id, seq, kind, payload)
                         VALUES (?1, ?2, ?3, ?4)",
                    )?;
                    let total = if t == 0 { 7000 } else { 5000 };
                    for seq in 0..total {
                        let (kind, payload) = match seq % 1000 {
                            0 => ("message", r#"{"role":"user","text":"go"}"#),
                            999 if seq < 5000 => ("turn_end", "{}"),
                            n if n % 3 == 0 => ("tool", r#"{"type":"toolCall","title":"Read"}"#),
                            _ => (
                                "message",
                                r#"{"type":"messageChunk","role":"agent","text":"a streamed chunk"}"#,
                            ),
                        };
                        stmt.execute(rusqlite::params![id, seq + 1, kind, payload])?;
                    }
                }
                tx.commit()?;
                Ok(())
            })
            .unwrap();
        for label in ["cold", "warm", "warm"] {
            let start = Instant::now();
            read(&store);
            eprintln!("{label} snapshot: {:?}", start.elapsed());
        }
        let start = Instant::now();
        for _ in 0..20 {
            store
                .thread_event_page("t1", None, None, Some(2000))
                .unwrap();
        }
        eprintln!("20 pages of 2000: {:?}", start.elapsed());
        let start = Instant::now();
        for i in 0..200 {
            store
                .append_event("t1", "tool", &format!("{{\"n\":{i}}}"))
                .unwrap();
        }
        eprintln!("200 appends: {:?}", start.elapsed());
    }
}
