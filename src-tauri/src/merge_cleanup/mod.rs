//! Delete once merged: a thread the user ticks is torn down, branch and all, when its branch's
//! pull request is merged on GitHub.
//!
//! A pull request counts as the branch's when GitHub merged it with the branch's commit as its
//! head, or one the branch's commit is part of: so a squash merge counts, an old pull request
//! from a reused branch name doesn't, and commits made after the merge keep the thread. A thread
//! that would lose work isn't deleted: uncommitted changes, or other threads in its workspace,
//! skip it with a toast (once for each reason) and leave the box ticked. A thread still working
//! waits for its turn to end. Checks run while the app is open: every two minutes, and as soon as
//! the box is ticked.

mod store;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use serde::Deserialize;

use crate::error::{Error, Result};
use crate::feedback::{ToastPart, ToastRaisedPayload, ToastTone};
use crate::github::{Gh, RepoSlug};
use crate::state::AppState;

pub(crate) use store::live_in;

const SWEEP_INTERVAL: Duration = Duration::from_secs(120);
const FIRST_SWEEP_AFTER: Duration = Duration::from_secs(20);

/// A pull request GitHub merged from a branch, by the commit that was its head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergedPr {
    pub number: i64,
    pub head_oid: String,
}

/// Where merged pull requests are looked up: `gh` in the app, a list in tests.
pub(crate) trait MergedPrs {
    async fn merged_from(&self, repo: &RepoSlug, branch: &str) -> Result<Vec<MergedPr>>;
}

impl MergedPrs for Gh {
    async fn merged_from(&self, repo: &RepoSlug, branch: &str) -> Result<Vec<MergedPr>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Listed {
            number: i64,
            head_ref_oid: String,
        }
        let repo = repo.full_name();
        let output = self
            .output(
                None,
                &[
                    "pr",
                    "list",
                    "--repo",
                    &repo,
                    "--head",
                    branch,
                    "--state",
                    "merged",
                    "--json",
                    "number,headRefOid",
                    "--limit",
                    "20",
                ],
                &[],
            )
            .await?;
        if !output.status.success() {
            return Err(Error::Github(format!(
                "gh pr list failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }
        let listed: Vec<Listed> = serde_json::from_slice(&output.stdout)
            .map_err(|error| Error::Github(format!("gh pr list: {error}")))?;
        Ok(listed
            .into_iter()
            .map(|pr| MergedPr {
                number: pr.number,
                head_oid: pr.head_ref_oid,
            })
            .collect())
    }
}

/// Why a merged thread was kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kept {
    Uncommitted,
    OtherThreads,
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    /// Not merged yet, or not something this can delete: nothing to do.
    Untouched,
    /// Its workspace is busy (setting up, being torn down, or a turn running); look again later.
    Waiting,
    Kept(Kept, i64),
    Deleted(i64),
}

/// The sweep's own state: one sweep at a time, and which skips the user was already told about.
#[derive(Default)]
pub struct MergeCleanup {
    sweeping: tokio::sync::Mutex<()>,
    told: Mutex<HashMap<String, Kept>>,
}

impl MergeCleanup {
    /// Whether to tell the user `thread_id` was kept for `why`: only the first time in a row.
    fn first_telling(&self, thread_id: &str, why: Kept) -> bool {
        let Ok(mut told) = self.told.lock() else {
            return true;
        };
        told.insert(thread_id.to_string(), why) != Some(why)
    }

    fn forget(&self, thread_id: &str) {
        if let Ok(mut told) = self.told.lock() {
            told.remove(thread_id);
        }
    }
}

pub fn start(state: &AppState) {
    let state = state.clone();
    tauri::async_runtime::spawn(async move {
        // Not at launch, with every other background job: nothing merged is in a hurry to go.
        let first = tokio::time::Instant::now() + FIRST_SWEEP_AFTER;
        let mut interval = tokio::time::interval_at(first, SWEEP_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            sweep(&state, &state.github.gh).await;
        }
    });
}

/// Looks at every ticked thread once, deleting the ones whose pull request was merged.
pub(crate) async fn sweep(state: &AppState, prs: &impl MergedPrs) {
    let _one_at_a_time = state.merge_cleanup.sweeping.lock().await;
    let thread_ids = match state.store.threads_deleting_when_merged() {
        Ok(ids) => ids,
        Err(error) => {
            log::warn!("reading threads to delete once merged: {error}");
            return;
        }
    };
    for thread_id in thread_ids {
        let outcome = match consider(state, prs, &thread_id).await {
            Ok(outcome) => outcome,
            Err(error) => {
                log::warn!("checking whether {thread_id}'s branch was merged: {error}");
                continue;
            }
        };
        report(state, &thread_id, outcome).await;
    }
}

async fn consider(state: &AppState, prs: &impl MergedPrs, thread_id: &str) -> Result<Outcome> {
    let Some(thread) = state.store.thread_by_id(thread_id)? else {
        return Ok(Outcome::Untouched);
    };
    if thread.retired {
        return Ok(Outcome::Untouched);
    }
    let record = state.workspaces.get(&thread.workspace_id).await?;
    if !record.status.is_settled() || thread.status.is_working() {
        return Ok(Outcome::Waiting);
    }

    let Some(number) = merged_pr(state, prs, &record).await? else {
        return Ok(Outcome::Untouched);
    };

    let others = state
        .store
        .threads_for_workspace(&record.id)?
        .into_iter()
        .any(|other| other.id != thread.id && !other.retired);
    if others {
        return Ok(Outcome::Kept(Kept::OtherThreads, number));
    }
    // The teardown dialog's own check: it asks first when changes would be lost, or git can't say.
    let preview = crate::teardown::preview(state, &record.id).await?;
    if preview.data_loss.ask_first {
        return Ok(Outcome::Kept(Kept::Uncommitted, number));
    }

    crate::teardown::execute(
        state,
        &crate::teardown::TeardownInput {
            workspace_id: record.id.clone(),
            delete_branch: true,
        },
    )
    .await?;
    Ok(Outcome::Deleted(number))
}

/// The merged pull request whose head has everything the workspace's branch has, if any.
async fn merged_pr(
    state: &AppState,
    prs: &impl MergedPrs,
    record: &crate::workspaces::WorkspaceRecord,
) -> Result<Option<i64>> {
    let worktree = Path::new(&record.worktree_path);
    let repo = Path::new(&record.repo_path);
    let (git_dir, tip) = if worktree.is_dir() {
        (worktree, "HEAD".to_string())
    } else if repo.is_dir() {
        (repo, format!("refs/heads/{}", record.branch))
    } else {
        return Ok(None);
    };
    let Ok(local) = state.git.commit_of(git_dir, &tip).await else {
        return Ok(None);
    };
    let slug = RepoSlug::of_origin(&state.git, repo).await?;
    for pr in prs.merged_from(&slug, &record.branch).await? {
        if pr.head_oid == local {
            return Ok(Some(pr.number));
        }
        // The pull request was pushed to after this branch's last commit; a head git hasn't
        // fetched can't be compared, so it doesn't count.
        if state
            .git
            .is_ancestor(git_dir, &local, &pr.head_oid)
            .await
            .unwrap_or(false)
        {
            return Ok(Some(pr.number));
        }
    }
    Ok(None)
}

async fn report(state: &AppState, thread_id: &str, outcome: Outcome) {
    match outcome {
        Outcome::Untouched => state.merge_cleanup.forget(thread_id),
        Outcome::Waiting => {}
        Outcome::Deleted(number) => {
            state.merge_cleanup.forget(thread_id);
            state.out.toast_parts(
                ToastTone::Ok,
                vec![ToastPart::text(format!(
                    "Deleted a thread once #{number} merged."
                ))],
                None,
            );
        }
        Outcome::Kept(why, number) => {
            if !state.merge_cleanup.first_telling(thread_id, why) {
                return;
            }
            let workspace_id = state
                .store
                .thread_by_id(thread_id)
                .ok()
                .flatten()
                .map(|thread| thread.workspace_id);
            let reason = match why {
                Kept::Uncommitted => "it has uncommitted changes",
                Kept::OtherThreads => "its workspace has other threads",
            };
            state.out.toast(ToastRaisedPayload {
                tone: ToastTone::Default,
                parts: vec![ToastPart::text(format!(
                    "#{number} merged, but the thread was kept: {reason}."
                ))],
                thread_id: workspace_id.as_ref().map(|_| thread_id.to_string()),
                workspace_id,
            });
        }
    }
}

pub mod commands {
    use tauri::State;

    use crate::error::Result;
    use crate::state::AppState;

    #[tauri::command]
    #[specta::specta]
    pub async fn set_delete_when_merged(
        thread_id: String,
        on: bool,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::choose(&state, &thread_id, on)
    }

    /// Asks GitHub whether the workspace's branch was merged, and keeps the answer on the
    /// workspace: the sidebar's merged icon for a branch gh-stack doesn't know.
    #[tauri::command]
    #[specta::specta]
    pub async fn check_workspace_merged(
        workspace_id: String,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::check_merged(&state, &state.github.gh, &workspace_id).await
    }
}

/// Records the pull request GitHub merged from the workspace's branch, once; it stays merged.
pub(crate) async fn check_merged(
    state: &AppState,
    prs: &impl MergedPrs,
    workspace_id: &str,
) -> Result<()> {
    let Some(row) = state.store.workspace_by_id(workspace_id)? else {
        return Ok(());
    };
    if row.merged_pr_number.is_some() {
        return Ok(());
    }
    let record = state.workspaces.get(workspace_id).await?;
    if let Some(number) = merged_pr(state, prs, &record).await? {
        state.store.set_workspace_merged_pr(workspace_id, number)?;
        state.out.changed();
    }
    Ok(())
}

/// Ticks or unticks Delete once merged, from the window or a phone. Ticking looks at once, so a
/// pull request already merged doesn't wait for the next check.
pub fn choose(state: &AppState, thread_id: &str, on: bool) -> Result<()> {
    set(state, thread_id, on)?;
    if on {
        let state = state.clone();
        tauri::async_runtime::spawn(async move {
            sweep(&state, &state.github.gh).await;
        });
    }
    Ok(())
}

fn set(state: &AppState, thread_id: &str, on: bool) -> Result<()> {
    let thread = state
        .store
        .thread_by_id(thread_id)?
        .ok_or_else(|| Error::Workspace(format!("no thread {thread_id}")))?;
    if thread.retired {
        return Err(Error::Workspace(
            "This thread can't be continued, so it can't be deleted once merged.".into(),
        ));
    }
    state.store.set_delete_when_merged(thread_id, on)?;
    if !on {
        state.merge_cleanup.forget(thread_id);
    }
    state.out.changed();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::git::fixtures::git;
    use crate::model::{ThreadRole, ThreadStatus, WorkspaceKind, WorkspaceLifecycle};
    use crate::store::types::{RepoRecord, ThreadRow, WorkspaceRow};

    /// GitHub, as a fixed list of merged pull requests per branch.
    #[derive(Default)]
    struct Merged(Vec<(String, MergedPr)>);

    impl MergedPrs for Merged {
        async fn merged_from(&self, repo: &RepoSlug, branch: &str) -> Result<Vec<MergedPr>> {
            assert_eq!(repo.full_name(), "acme/app");
            Ok(self
                .0
                .iter()
                .filter(|(head, _)| head == branch)
                .map(|(_, pr)| pr.clone())
                .collect())
        }
    }

    fn commit(dir: &Path, message: &str) -> String {
        git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
        git(dir, &["rev-parse", "HEAD"])
    }

    struct Fixture {
        state: AppState,
        recording: std::sync::Arc<crate::feedback::RecordingOutput>,
        repo: PathBuf,
        worktree: PathBuf,
        _root: tempfile::TempDir,
    }

    /// A repo with `origin` on GitHub, and an idle workspace for `feat/x` in a worktree beside it
    /// with one commit of its own, ticked to delete once merged.
    async fn ticked() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("app");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(
            &repo,
            &["remote", "add", "origin", "git@github.com:acme/app.git"],
        );
        commit(&repo, "first");
        let worktree = root.path().join("trees").join("feat-x");
        let (state, recording) =
            AppState::recorded(crate::paths::DataDir::new(std::env::temp_dir()));
        state
            .store
            .upsert_repo(&RepoRecord {
                path: repo.to_str().unwrap().into(),
                name: "app".into(),
                ..crate::store::fixtures::repo("r1")
            })
            .unwrap();
        let row = WorkspaceRow::new(
            WorkspaceKind::Lead,
            "w",
            "r1",
            "Work",
            "feat/x",
            "main",
            worktree.to_str().unwrap(),
        );
        let repo_record = state.store.repo_by_id("r1").unwrap().unwrap();
        state
            .workspaces
            .register(
                row,
                &ThreadRow::new("t", "w", ThreadRole::Lead, "claude"),
                &Default::default(),
                "",
                &repo_record,
            )
            .await
            .unwrap();
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                worktree.to_str().unwrap(),
            ],
        );
        commit(&worktree, "work");

        state
            .workspaces
            .set_status("w", WorkspaceLifecycle::Ready)
            .await
            .unwrap();
        state
            .workspaces
            .set_thread_status("t", "w", ThreadStatus::Idle)
            .await
            .unwrap();
        set(&state, "t", true).unwrap();
        Fixture {
            state,
            recording,
            repo,
            worktree,
            _root: root,
        }
    }

    impl Fixture {
        fn head(&self) -> String {
            git(&self.worktree, &["rev-parse", "HEAD"])
        }

        fn merged_at(&self, head_oid: String) -> Merged {
            Merged(vec![(
                "feat/x".into(),
                MergedPr {
                    number: 12,
                    head_oid,
                },
            )])
        }

        fn deleted(&self) -> bool {
            self.state
                .store
                .workspace_by_id("w")
                .unwrap()
                .unwrap()
                .archived_at
                .is_some()
        }

        fn branch_exists(&self) -> bool {
            crate::git::fixtures::branch_exists(&self.repo, "feat/x")
        }
    }

    #[tokio::test]
    async fn a_merged_branch_is_deleted_with_its_worktree() {
        let fixture = ticked().await;
        let merged = fixture.merged_at(fixture.head());

        sweep(&fixture.state, &merged).await;

        assert!(fixture.deleted());
        assert!(!fixture.worktree.exists());
        assert!(!fixture.branch_exists());
        assert!(
            fixture
                .recording
                .toasts()
                .iter()
                .any(|toast| toast.contains("#12 merged")),
            "{:?}",
            fixture.recording.toasts()
        );
    }

    fn merged_number(state: &AppState) -> Option<i64> {
        state
            .store
            .workspace_by_id("w")
            .unwrap()
            .unwrap()
            .merged_pr_number
    }

    #[tokio::test]
    async fn a_merge_is_kept_on_the_workspace_until_it_checks_out_another_branch() {
        let fixture = ticked().await;

        check_merged(&fixture.state, &Merged::default(), "w")
            .await
            .unwrap();
        assert_eq!(merged_number(&fixture.state), None);

        check_merged(&fixture.state, &fixture.merged_at(fixture.head()), "w")
            .await
            .unwrap();
        assert_eq!(merged_number(&fixture.state), Some(12));

        // Once merged it stays merged, without asking GitHub again.
        check_merged(&fixture.state, &Merged::default(), "w")
            .await
            .unwrap();
        assert_eq!(merged_number(&fixture.state), Some(12));

        let worktree = fixture.worktree.to_str().unwrap();
        let store = &fixture.state.store;
        store
            .set_workspace_checkout("w", "feat/x", worktree)
            .unwrap();
        assert_eq!(merged_number(&fixture.state), Some(12));
        store
            .set_workspace_checkout("w", "feat/y", worktree)
            .unwrap();
        assert_eq!(merged_number(&fixture.state), None);
    }

    #[tokio::test]
    async fn an_unticked_thread_is_left_alone() {
        let fixture = ticked().await;
        set(&fixture.state, "t", false).unwrap();

        sweep(&fixture.state, &fixture.merged_at(fixture.head())).await;

        assert!(!fixture.deleted());
    }

    #[tokio::test]
    async fn a_branch_with_no_merged_pull_request_stays() {
        let fixture = ticked().await;

        sweep(&fixture.state, &Merged::default()).await;

        assert!(!fixture.deleted());
        assert!(fixture.worktree.exists());
    }

    /// A pull request merged from an earlier branch of the same name doesn't have this branch's
    /// commits, and neither does one merged before more work was committed.
    #[tokio::test]
    async fn a_merge_without_the_branchs_last_commit_does_not_count() {
        let fixture = ticked().await;
        let merged_head = fixture.head();
        commit(&fixture.worktree, "after the merge");

        sweep(&fixture.state, &fixture.merged_at(merged_head)).await;
        assert!(!fixture.deleted());

        sweep(&fixture.state, &fixture.merged_at("0".repeat(40))).await;
        assert!(!fixture.deleted());
    }

    /// Commits pushed to the pull request from elsewhere, after the branch's last one.
    #[tokio::test]
    async fn a_pull_request_that_moved_past_the_branch_counts() {
        let fixture = ticked().await;
        let branch_head = fixture.head();
        let later = commit(&fixture.worktree, "pushed from elsewhere");
        git(&fixture.worktree, &["reset", "-q", "--hard", &branch_head]);

        sweep(&fixture.state, &fixture.merged_at(later)).await;

        assert!(fixture.deleted());
    }

    #[tokio::test]
    async fn uncommitted_changes_keep_the_thread_and_say_so_once() {
        let fixture = ticked().await;
        std::fs::write(fixture.worktree.join("draft.txt"), "x").unwrap();
        let merged = fixture.merged_at(fixture.head());

        sweep(&fixture.state, &merged).await;
        sweep(&fixture.state, &merged).await;

        assert!(!fixture.deleted());
        assert!(fixture.worktree.join("draft.txt").exists());
        let kept: Vec<_> = fixture
            .recording
            .toasts()
            .into_iter()
            .filter(|toast| toast.contains("uncommitted changes"))
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert_eq!(
            fixture.state.store.threads_deleting_when_merged().unwrap(),
            vec!["t".to_string()],
            "still ticked"
        );

        // Once the changes are gone, the next check deletes it.
        std::fs::remove_file(fixture.worktree.join("draft.txt")).unwrap();
        sweep(&fixture.state, &merged).await;
        assert!(fixture.deleted());
    }

    #[tokio::test]
    async fn other_threads_in_the_workspace_keep_it() {
        let fixture = ticked().await;
        fixture
            .state
            .store
            .execute(
                "INSERT INTO threads (id, workspace_id, title, engine, status)
                     VALUES ('t2', 'w', 'Other', 'claude', 'idle')",
                [],
            )
            .unwrap();

        sweep(&fixture.state, &fixture.merged_at(fixture.head())).await;

        assert!(!fixture.deleted());
        assert!(
            fixture
                .recording
                .toasts()
                .iter()
                .any(|toast| toast.contains("other threads"))
        );
    }

    #[tokio::test]
    async fn a_working_thread_waits_for_its_turn_to_end() {
        let fixture = ticked().await;
        fixture
            .state
            .workspaces
            .set_thread_status("t", "w", ThreadStatus::Running)
            .await
            .unwrap();
        let merged = fixture.merged_at(fixture.head());

        sweep(&fixture.state, &merged).await;
        assert!(!fixture.deleted());

        fixture
            .state
            .workspaces
            .set_thread_status("t", "w", ThreadStatus::Idle)
            .await
            .unwrap();
        sweep(&fixture.state, &merged).await;
        assert!(fixture.deleted());
    }

    #[tokio::test]
    async fn a_deleted_workspace_is_no_longer_ticked() {
        let fixture = ticked().await;
        sweep(&fixture.state, &fixture.merged_at(fixture.head())).await;
        assert!(fixture.deleted());
        assert!(
            fixture
                .state
                .store
                .threads_deleting_when_merged()
                .unwrap()
                .is_empty()
        );
    }
}
