use std::path::{Path, PathBuf};

use crate::app::WorkspaceAppStatus;
use crate::error::Result;
use crate::state::AppState;
use crate::workspaces::WorkspaceRecord;

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeardownDataLoss {
    /// The worktree teardown deletes has uncommitted changes, or git couldn't say, so the user
    /// confirms first. Unpushed commits alone don't ask: the branch is then kept by default.
    pub ask_first: bool,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeardownPreview {
    pub workspace_id: String,
    pub workspace_name: String,
    pub branch: String,
    pub worktree_path: String,
    pub app_running: bool,
    pub delete_branch_default: bool,
    pub data_loss: TeardownDataLoss,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TeardownInput {
    pub workspace_id: String,
    pub delete_branch: bool,
}

pub async fn preview(state: &AppState, workspace_id: &str) -> Result<TeardownPreview> {
    let record = state.workspaces.get(workspace_id).await?;
    let pr_number = state.workspaces.pr_number(workspace_id).await?;
    let worktree = PathBuf::from(&record.worktree_path);

    // A count git couldn't give is at risk: the warning says so and the branch is kept.
    let uncommitted = count_uncommitted_files(state, &worktree).await;
    let unpushed = if worktree.is_dir() {
        match state.git.commits_only_here(&worktree, &record.base).await {
            Ok(count) => Some(count),
            Err(error) => {
                log::warn!("counting {workspace_id}'s unpushed commits: {error}");
                None
            }
        }
    } else {
        Some(0)
    };

    let branch = record.branch.clone();
    Ok(TeardownPreview {
        workspace_id: workspace_id.to_string(),
        workspace_name: record.name.clone(),
        branch: branch.clone(),
        worktree_path: record.worktree_path.clone(),
        app_running: matches!(
            state.apps.runtime(workspace_id).status,
            WorkspaceAppStatus::Starting | WorkspaceAppStatus::Running
        ),
        // A branch holding the only copy of its commits stays, so a later thread can pick it up.
        // One whose worktree was never made may not be this workspace's to delete.
        delete_branch_default: pr_number.is_none() && unpushed == Some(0) && worktree.is_dir(),
        data_loss: TeardownDataLoss {
            ask_first: uncommitted != Some(0),
            warning: data_loss_warning(uncommitted, unpushed),
        },
    })
}

/// Setup still running stops too: its command's process is stopped with the rest, and its run is
/// cancelled once any worktree it was adding is there to remove.
pub async fn execute(state: &AppState, input: &TeardownInput) -> Result<()> {
    let record = state.workspaces.begin_teardown(&input.workspace_id).await?;
    state.out.changed();

    let thread_ids: Vec<String> = state
        .store
        .threads_for_workspace(&input.workspace_id)?
        .into_iter()
        .map(|thread| thread.id)
        .collect();

    if let Err(error) = run_teardown_steps(state, &record, input.delete_branch, &thread_ids).await {
        // Handed back even if a thread couldn't be settled: a workspace left marked as tearing
        // down is hidden, and can't be torn down again until the app restarts.
        if let Err(restore) = crate::turn::settle_stopped(state, &thread_ids).await {
            log::warn!(
                "settling {}'s threads after teardown: {restore}",
                input.workspace_id
            );
        }
        if let Err(restore) = state
            .workspaces
            .hand_back(&input.workspace_id, record.status)
            .await
        {
            log::warn!("restoring {} after teardown: {restore}", input.workspace_id);
        }
        state.out.changed();
        return Err(error);
    }

    let created_at_ms = state
        .store
        .workspace_by_id(&input.workspace_id)
        .ok()
        .flatten()
        .map(|workspace| workspace.created_at_ms);
    state.workspaces.archive(&input.workspace_id).await?;
    state.forget_workspace(&input.workspace_id).await;
    crate::usage_log::record(
        &state.store,
        crate::usage_log::UsageEvent::WorkspaceDeleted {
            workspace_id: input.workspace_id.clone(),
            repo: state.store.repo(&record.repo_id).ok().map(|repo| repo.name),
            workspace_kind: record.kind.as_str().to_string(),
            thread_ids,
            age_ms: created_at_ms
                .and_then(|created| u64::try_from(crate::time::unix_ms() - created).ok()),
            branch_deleted: input.delete_branch,
        },
    );

    state.out.changed();

    Ok(())
}

/// Deleting a thread must not leave it behind because its folder, its repo or git's records of
/// them went missing or broke outside Cormux. Only a refusal that protects work stops it: git
/// declining to remove a worktree it can read.
async fn run_teardown_steps(
    state: &AppState,
    record: &WorkspaceRecord,
    delete_branch: bool,
    thread_ids: &[String],
) -> Result<()> {
    // An agent that won't stop goes with its process group when the app lets go of it; it
    // mustn't keep the thread from being deleted.
    if let Err(error) = crate::turn::stop_engines(state, thread_ids).await {
        log::warn!("stopping {}'s agents for teardown: {error}", record.id);
    }
    state.process.stop_workspace_sessions(&record.id).await;
    let _setup = state.setup.cancel(&record.id).await;

    let repo = PathBuf::from(&record.repo_path);
    let repo_found = repo.is_dir();
    remove_worktree(state, record, &repo, repo_found).await?;
    if !repo_found {
        log::warn!(
            "{}'s repo {} is gone; nothing to clean up in git",
            record.id,
            repo.display()
        );
        return Ok(());
    }
    // A worktree deleted outside Cormux is still registered, and git won't delete a branch it
    // thinks is checked out there.
    if let Err(error) = state.git.worktree_prune(&repo).await {
        log::warn!("pruning {}'s worktrees: {error}", repo.display());
    }
    if delete_branch && let Err(error) = delete_branch_of(state, &repo, &record.branch).await {
        // The worktree is gone by now; keeping the branch is no reason to keep the thread.
        log::warn!("keeping {} after teardown: {error}", record.branch);
        state.out.toast(crate::feedback::ToastRaisedPayload {
            tone: crate::feedback::ToastTone::Bad,
            parts: vec![crate::feedback::ToastPart::Text {
                value: format!("Kept the branch {}: {error}", record.branch),
            }],
            workspace_id: None,
            thread_id: None,
            ..Default::default()
        });
    }
    Ok(())
}

async fn remove_worktree(
    state: &AppState,
    record: &WorkspaceRecord,
    repo: &Path,
    repo_found: bool,
) -> Result<()> {
    if record.worktree_path.trim().is_empty() {
        return Ok(());
    }
    let worktree = PathBuf::from(&record.worktree_path);
    if !worktree.exists() {
        return Ok(());
    }
    // A worktree git can read goes through git, with --force only for changes the dialog
    // already warned about. One it can't read (its repo moved, its `.git` link broke, or it's
    // no longer a worktree at all) was warned about as unreadable, and is deleted from disk.
    if repo_found && let Ok(status) = state.git.status_porcelain(&worktree).await {
        let force = !status.trim().is_empty();
        match state.git.worktree_remove(repo, &worktree, force).await {
            Ok(()) => return Ok(()),
            Err(error) if git_owns(state, repo, &worktree).await => return Err(error),
            Err(error) => {
                log::warn!(
                    "{} isn't one of {}'s worktrees ({error}); deleting the folder",
                    worktree.display(),
                    repo.display()
                );
            }
        }
    }
    delete_folder(&worktree, repo)
}

/// Whether git still lists `worktree` as one of `repo`'s.
async fn git_owns(state: &AppState, repo: &Path, worktree: &Path) -> bool {
    let Ok(listed) = state.git.worktree_paths(repo).await else {
        return false;
    };
    let wanted = worktree
        .canonicalize()
        .unwrap_or_else(|_| worktree.to_path_buf());
    listed
        .iter()
        .any(|path| path.canonicalize().unwrap_or_else(|_| path.clone()) == wanted)
}

/// Deletes what's left of a worktree folder, refusing anything that could be more than that:
/// the repo itself or a folder holding it, a filesystem root or home, or a standalone repo.
fn delete_folder(worktree: &Path, repo: &Path) -> Result<()> {
    let folder = worktree
        .canonicalize()
        .unwrap_or_else(|_| worktree.to_path_buf());
    let repo = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let home = crate::paths::home().and_then(|home| home.canonicalize().ok());
    let refused = folder.parent().is_none()
        || home.as_deref() == Some(folder.as_path())
        || repo.starts_with(&folder)
        || folder.join(".git").is_dir();
    if refused {
        return Err(crate::error::Error::Workspace(format!(
            "{} doesn't look like a worktree Cormux made, so it wasn't deleted. Delete it \
             yourself, then delete the thread again.",
            worktree.display()
        )));
    }
    std::fs::remove_dir_all(&folder).map_err(|error| {
        crate::error::Error::Workspace(format!("couldn't delete {}: {error}", folder.display()))
    })
}

async fn delete_branch_of(state: &AppState, repo: &Path, branch: &str) -> Result<()> {
    // Setup that failed early never made the branch, and there's nothing to delete.
    let branch_ref = format!("refs/heads/{branch}");
    if state.git.ref_exists(repo, &branch_ref).await? {
        state.git.branch_delete(repo, branch).await?;
    }
    Ok(())
}

async fn count_uncommitted_files(state: &AppState, worktree: &Path) -> Option<u32> {
    if !worktree.is_dir() {
        return Some(0);
    }
    match state.git.numstat(worktree).await {
        Ok(files) => Some(files.len() as u32),
        Err(error) => {
            log::warn!(
                "counting uncommitted files in {}: {error}",
                worktree.display()
            );
            None
        }
    }
}

/// `None` is a count git couldn't give.
fn data_loss_warning(uncommitted: Option<u32>, unpushed: Option<u32>) -> Option<String> {
    let mut parts = Vec::new();
    let uncommitted_files = match uncommitted {
        Some(count) => count,
        None => {
            parts.push("Couldn't tell whether the worktree has uncommitted changes; any will be discarded.".to_string());
            0
        }
    };
    let unpushed_commits = match unpushed {
        Some(count) => count,
        None => {
            parts.push(
                "Couldn't tell whether the branch has commits found nowhere else.".to_string(),
            );
            0
        }
    };
    if uncommitted_files > 0 {
        let label = if uncommitted_files == 1 {
            "1 uncommitted file change".into()
        } else {
            format!("{uncommitted_files} uncommitted file changes")
        };
        parts.push(format!("{label} will be discarded."));
    }
    if unpushed_commits > 0 {
        let label = if unpushed_commits == 1 {
            "1 unpushed commit".into()
        } else {
            format!("{unpushed_commits} unpushed commits")
        };
        parts.push(format!("{label} will be lost if you delete the branch."));
    }
    if parts.is_empty() {
        return None;
    }
    Some(format!("{} This can't be undone.", parts.join(" ")))
}

pub mod commands {
    use tauri::State;

    use crate::error::Result;
    use crate::state::AppState;

    use super::{TeardownInput, TeardownPreview};

    #[tauri::command]
    #[specta::specta]
    pub async fn get_teardown_preview(
        workspace_id: String,
        state: State<'_, AppState>,
    ) -> Result<TeardownPreview> {
        super::preview(&state, &workspace_id).await
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn teardown_workspace(
        input: TeardownInput,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::execute(&state, &input).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ThreadRole, ThreadStatus, WorkspaceKind, WorkspaceLifecycle};
    use crate::store::types::{RepoRecord, ThreadRow, WorkspaceRow};

    async fn registered(worktree: &str) -> AppState {
        registered_in("/tmp/app", worktree).await
    }

    async fn registered_in(repo: &str, worktree: &str) -> AppState {
        let (state, _recording) =
            AppState::recorded(crate::paths::DataDir::new(std::env::temp_dir()));
        state
            .store
            .upsert_repo(&RepoRecord {
                path: repo.into(),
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
            worktree,
        );
        let repo = state.store.repo_by_id("r1").unwrap().unwrap();
        state
            .workspaces
            .register(
                row,
                &ThreadRow::new("t", "w", ThreadRole::Lead, "claude"),
                &Default::default(),
                "",
                &repo,
            )
            .await
            .unwrap();
        state
    }

    /// Teardown used to leave a workspace mid-setup marked as provisioning, so setup carried on
    /// into the folder being deleted.
    #[tokio::test]
    async fn a_workspace_mid_setup_is_torn_down_and_its_setup_told() {
        let state = registered("/tmp/cormux-no-such-worktree").await;
        state.stacks.remember_unstacked("w", "feat");

        execute(
            &state,
            &TeardownInput {
                workspace_id: "w".into(),
                delete_branch: false,
            },
        )
        .await
        .unwrap();

        assert!(state.workspaces.get("w").await.is_err());
        let archived = state.store.workspace_by_id("w").unwrap().unwrap();
        assert!(archived.archived_at.is_some());
        assert_eq!(archived.status, WorkspaceLifecycle::TearingDown);
        assert!(!state.stacks.recently_unstacked("w", "feat"));
    }

    /// Bug: a workspace whose setup failed before making its worktree defaulted to deleting a
    /// branch that was never made, so every teardown failed on `branch -D` with no dialog to
    /// untick it.
    #[tokio::test]
    async fn a_workspace_whose_worktree_was_never_made_tears_down_and_keeps_branches_by_default() {
        let repo = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(repo.path())
                .output()
                .unwrap()
                .status;
            assert!(status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        let state = registered_in(
            repo.path().to_str().unwrap(),
            "/tmp/cormux-no-such-worktree",
        )
        .await;
        state
            .workspaces
            .set_status("w", WorkspaceLifecycle::ProvisioningFailed)
            .await
            .unwrap();

        let preview = preview(&state, "w").await.unwrap();
        assert!(!preview.delete_branch_default);
        assert!(!preview.data_loss.ask_first);

        execute(
            &state,
            &TeardownInput {
                workspace_id: "w".into(),
                delete_branch: true,
            },
        )
        .await
        .unwrap();
        let archived = state.store.workspace_by_id("w").unwrap().unwrap();
        assert!(archived.archived_at.is_some());
    }

    /// Bug: when git couldn't count the uncommitted files the preview sent 0, and the dialog
    /// tore the worktree down without asking.
    #[tokio::test]
    async fn a_worktree_git_cannot_read_is_asked_about_first() {
        let folder = tempfile::tempdir().unwrap();
        let worktree = folder.path().join("not-a-repo");
        let state = registered(worktree.to_str().unwrap()).await;
        std::fs::create_dir(&worktree).unwrap();

        let preview = preview(&state, "w").await.unwrap();

        assert!(preview.data_loss.ask_first);
        let warning = preview.data_loss.warning.unwrap();
        assert!(warning.contains("uncommitted changes"), "{warning}");
        assert!(!preview.delete_branch_default);

        let state = registered("/tmp/cormux-no-such-worktree").await;
        let preview = super::preview(&state, "w").await.unwrap();
        assert!(!preview.data_loss.ask_first);
    }

    /// Bug: any setup command or app run that had ever finished left a session record, so the
    /// dialog said it would stop "the running app" when none was running.
    #[tokio::test]
    async fn the_app_only_reads_as_running_while_it_runs() {
        let state = registered("/tmp/cormux-no-such-worktree").await;
        let exit = state
            .process
            .run_to_exit(
                crate::process::SessionId::of_workspace("w", "setup-0"),
                &crate::process::ShellCommand {
                    cmd: "true".into(),
                    cwd: std::env::temp_dir(),
                    env: Vec::new(),
                },
                std::time::Duration::from_secs(10),
                Some("w"),
            )
            .await
            .unwrap();
        assert_eq!(exit, crate::process::Exit::Code(0));

        assert!(!preview(&state, "w").await.unwrap().app_running);
    }

    /// A folder holding a repo of its own is never deleted as a worktree; the teardown fails.
    #[tokio::test]
    async fn a_failed_teardown_idles_the_threads_whose_engines_it_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let worktree = folder.path().join("own-repo");
        let state = registered(worktree.to_str().unwrap()).await;
        std::fs::create_dir_all(worktree.join(".git")).unwrap();
        state
            .workspaces
            .set_thread_status("t", "w", ThreadStatus::Running)
            .await
            .unwrap();

        let torn = execute(
            &state,
            &TeardownInput {
                workspace_id: "w".into(),
                delete_branch: false,
            },
        )
        .await;

        assert!(torn.is_err(), "a standalone repo isn't deleted");
        assert!(worktree.join(".git").is_dir());
        assert_ne!(
            state.workspaces.get("w").await.unwrap().status,
            WorkspaceLifecycle::TearingDown,
            "handed back, so it can be torn down again"
        );
        let thread = state.store.thread_by_id("t").unwrap().unwrap();
        assert_eq!(thread.status, ThreadStatus::Idle);
    }

    fn git(dir: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// A repo with one commit on `main`, and a workspace for `feat/x` checked out in a worktree
    /// beside it.
    async fn workspace_with_worktree(root: &Path) -> (AppState, PathBuf, PathBuf) {
        let repo = root.join("app");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "first",
            ],
        );
        let worktree = root.join("trees").join("feat-x");
        let state = registered_in(repo.to_str().unwrap(), worktree.to_str().unwrap()).await;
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
        (state, repo, worktree)
    }

    fn branch_exists(repo: &Path, branch: &str) -> bool {
        std::process::Command::new("git")
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .current_dir(repo)
            .status()
            .unwrap()
            .success()
    }

    async fn tear_down(state: &AppState, delete_branch: bool) -> Result<()> {
        execute(
            state,
            &TeardownInput {
                workspace_id: "w".into(),
                delete_branch,
            },
        )
        .await
    }

    fn archived(state: &AppState) -> bool {
        state
            .store
            .workspace_by_id("w")
            .unwrap()
            .unwrap()
            .archived_at
            .is_some()
    }

    #[tokio::test]
    async fn a_worktree_removes_with_its_branch() {
        let root = tempfile::tempdir().unwrap();
        let (state, repo, worktree) = workspace_with_worktree(root.path()).await;

        tear_down(&state, true).await.unwrap();

        assert!(archived(&state));
        assert!(!worktree.exists());
        assert!(!branch_exists(&repo, "feat/x"));
    }

    /// Bug: a worktree deleted outside Cormux stayed registered with git, so `branch -D` refused
    /// a branch git thought was still checked out, and the thread could never be deleted.
    #[tokio::test]
    async fn a_worktree_deleted_outside_cormux_tears_down_with_its_branch() {
        let root = tempfile::tempdir().unwrap();
        let (state, repo, worktree) = workspace_with_worktree(root.path()).await;
        std::fs::remove_dir_all(&worktree).unwrap();

        tear_down(&state, true).await.unwrap();

        assert!(archived(&state));
        assert!(!branch_exists(&repo, "feat/x"));
    }

    /// Bug: a folder left where the worktree was, that git no longer knows as one (emptied, or
    /// its `.git` link deleted), failed `git worktree remove` on every try.
    #[tokio::test]
    async fn a_folder_that_is_no_longer_a_worktree_is_deleted() {
        let root = tempfile::tempdir().unwrap();
        let (state, repo, worktree) = workspace_with_worktree(root.path()).await;
        std::fs::remove_file(worktree.join(".git")).unwrap();
        std::fs::write(worktree.join("left-behind.txt"), "x").unwrap();

        let preview = preview(&state, "w").await.unwrap();
        assert!(
            preview.data_loss.ask_first,
            "unreadable, so the dialog asks"
        );
        tear_down(&state, true).await.unwrap();

        assert!(archived(&state));
        assert!(!worktree.exists());
        assert!(!branch_exists(&repo, "feat/x"));
    }

    /// Bug: a repo moved or deleted failed every git call teardown made.
    #[tokio::test]
    async fn a_workspace_whose_repo_is_gone_tears_down() {
        let root = tempfile::tempdir().unwrap();
        let (state, repo, worktree) = workspace_with_worktree(root.path()).await;
        std::fs::remove_dir_all(&repo).unwrap();

        let preview = preview(&state, "w").await.unwrap();
        assert!(!preview.delete_branch_default);
        tear_down(&state, true).await.unwrap();

        assert!(archived(&state));
        assert!(!worktree.exists());
    }

    /// A branch git won't delete is kept and said so; the thread still goes.
    #[tokio::test]
    async fn a_branch_git_refuses_to_delete_does_not_keep_the_thread() {
        let root = tempfile::tempdir().unwrap();
        let (state, repo, worktree) = workspace_with_worktree(root.path()).await;
        // `main` is checked out in the repo itself, so `branch -D main` fails.
        state.workspaces.set_branch("w", "main").await.unwrap();

        tear_down(&state, true).await.unwrap();

        assert!(archived(&state));
        assert!(branch_exists(&repo, "main"));
        assert!(!worktree.exists());
    }

    #[test]
    fn a_folder_that_could_be_more_than_a_worktree_is_never_deleted() {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("app");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        assert!(delete_folder(root.path(), &repo).is_err(), "holds the repo");
        assert!(
            delete_folder(&repo, &root.path().join("other")).is_err(),
            "a repo"
        );
        assert!(delete_folder(Path::new("/"), &repo).is_err(), "the root");
        assert!(repo.is_dir());
    }

    #[test]
    fn data_loss_message_covers_uncommitted_and_unpushed() {
        let message = data_loss_warning(Some(2), Some(3)).unwrap();
        assert!(message.contains("2 uncommitted file changes"));
        assert!(message.contains("3 unpushed commits"));
    }

    #[test]
    fn no_warning_when_nothing_is_at_risk() {
        assert!(data_loss_warning(Some(0), Some(0)).is_none());
    }

    #[test]
    fn a_count_git_couldnt_give_is_at_risk() {
        let unknown_files = data_loss_warning(None, Some(0)).unwrap();
        assert!(
            unknown_files.contains("uncommitted changes"),
            "{unknown_files}"
        );
        let unknown_commits = data_loss_warning(Some(0), None).unwrap();
        assert!(unknown_commits.contains("commits"), "{unknown_commits}");
    }
}
