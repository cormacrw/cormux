//! Git state per workspace: how far it is behind its base, and every way its branch moves.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::RwLock;
use tokio::task::JoinSet;

use crate::error::{Error, Result};
use crate::feedback::{ToastPart, ToastTone};
use crate::git::Git;
use crate::repos::{BranchHold, BranchHolds};
use crate::state::AppState;
use crate::store::types::RepoRecord;
use crate::timeline::{BranchChange, TimelineStep};
use crate::workspaces::WorkspaceRecord;

const FETCH_INTERVAL: Duration = Duration::from_secs(300);
const BRANCH_WATCH_INTERVAL: Duration = Duration::from_secs(3);
/// With the window in the background and no phone connected, nobody sees a branch change until
/// the window is focused again, which looks at once.
const BRANCH_WATCH_BACKGROUND: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Default)]
struct Stats {
    behind: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceGitRuntime {
    pub workspace_id: String,
    pub behind: u32,
}

#[derive(Debug, Clone, Copy, Default)]
struct BranchMoves {
    held: usize,
    started: u64,
}

type MovesByWorkspace = HashMap<String, BranchMoves>;

/// Held by a Cormux operation that can move a workspace's HEAD, for as long as it can.
pub struct BranchMoveGuard {
    moves: Arc<Mutex<MovesByWorkspace>>,
    workspace_id: String,
}

impl Drop for BranchMoveGuard {
    fn drop(&mut self) {
        let mut moves = crate::sync::lock(&self.moves);
        if let Some(entry) = moves.get_mut(&self.workspace_id) {
            entry.held = entry.held.saturating_sub(1);
        }
    }
}

#[derive(Clone, Default)]
pub struct WorkspaceGit {
    stats: Arc<RwLock<HashMap<String, Stats>>>,
    /// Kept after the last guard drops: the count started is how the branch watcher sees an
    /// operation that came and went between its reads.
    moves: Arc<Mutex<MovesByWorkspace>>,
    /// Has the branch watcher look now: the window came to the front or was shown.
    look_now: Arc<tokio::sync::Notify>,
    /// One fetch of every repo at a time: launch asks from the timer and the first focus.
    fetching: crate::sync::SingleFlight,
    /// Branch watcher passes made, for tests to count.
    #[cfg(test)]
    watch_passes: Arc<std::sync::atomic::AtomicUsize>,
}

impl WorkspaceGit {
    /// Cormux's own branch operations check branches out and back as separate git calls, and
    /// adopt what they leave themselves; the branch watcher keeps out of a workspace while one
    /// is held.
    pub fn hold_branch(&self, workspace_id: &str) -> BranchMoveGuard {
        let mut moves = crate::sync::lock(&self.moves);
        let entry = moves.entry(workspace_id.to_string()).or_default();
        entry.held += 1;
        entry.started += 1;
        BranchMoveGuard {
            moves: Arc::clone(&self.moves),
            workspace_id: workspace_id.to_string(),
        }
    }

    /// The window came to the front: look for branches checked out elsewhere now, not on the
    /// slower background pass.
    pub fn window_focused(&self) {
        self.look_now.notify_one();
    }

    fn branch_moves(&self) -> MovesByWorkspace {
        crate::sync::lock(&self.moves).clone()
    }

    /// Whether a branch operation in `workspace_id` is held now or started after `before`.
    fn branch_moved_since(&self, before: &MovesByWorkspace, workspace_id: &str) -> bool {
        let now = crate::sync::lock(&self.moves)
            .get(workspace_id)
            .copied()
            .unwrap_or_default();
        let started_before = before.get(workspace_id).map_or(0, |moves| moves.started);
        now.held > 0 || now.started != started_before
    }

    /// Waits for the lock: a `try_read` here gave an empty map whenever a count was being
    /// written, so a snapshot taken mid-pull showed every workspace level.
    pub async fn snapshot(&self, workspace_ids: &[String]) -> Vec<WorkspaceGitRuntime> {
        let stats = self.stats.read().await;
        workspace_ids
            .iter()
            .map(|id| {
                let git = stats.get(id).cloned().unwrap_or_default();
                WorkspaceGitRuntime {
                    workspace_id: id.clone(),
                    behind: git.behind,
                }
            })
            .collect()
    }

    pub async fn forget(&self, workspace_id: &str) {
        self.stats.write().await.remove(workspace_id);
        crate::sync::lock(&self.moves).remove(workspace_id);
    }

    async fn patch(&self, workspace_id: &str, patch: impl FnOnce(&mut Stats)) {
        let mut stats = self.stats.write().await;
        patch(stats.entry(workspace_id.to_string()).or_default());
    }

    async fn apply(&self, updates: &[BehindUpdate]) {
        let mut stats = self.stats.write().await;
        for update in updates {
            stats.entry(update.workspace_id.clone()).or_default().behind = update.behind;
        }
    }
}

pub fn start(state: &AppState, on_screen: impl Fn() -> bool + Send + 'static) {
    let fetching = state.clone();
    tauri::async_runtime::spawn(async move {
        let mut interval = tokio::time::interval(FETCH_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            fetch_all(&fetching).await;
        }
    });

    tauri::async_runtime::spawn(watch_branches(state.clone(), on_screen));
}

/// The diff watcher only runs for the workspace on screen, so a checkout from a terminal or by
/// an agent in any other worktree would go unnoticed. Reading `HEAD` costs no process. Every few
/// seconds while someone could be looking (the window is on screen, focused or not, or the
/// runner is on for a phone), else every half minute. At once when the window comes to the
/// front, when the runner comes on, and when the diff watcher sees the open worktree's `HEAD`
/// move, so the header never trails the diff.
async fn watch_branches(state: AppState, on_screen: impl Fn() -> bool) {
    loop {
        let every = if on_screen() || state.remote.is_on() {
            BRANCH_WATCH_INTERVAL
        } else {
            BRANCH_WATCH_BACKGROUND
        };
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            () = state.workspace_git.look_now.notified() => {}
            () = state.diffs.head_moved() => {}
            () = state.remote.turned_on() => {}
        }
        #[cfg(test)]
        state
            .workspace_git
            .watch_passes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        adopt_outside_checkouts(&state).await;
    }
}

/// Fetches every repo and recounts. A call while one is running waits for it instead.
pub async fn fetch_all(state: &AppState) {
    let flight = state.workspace_git.fetching.clone();
    flight.run(fetch_all_now(state)).await;
}

async fn fetch_all_now(state: &AppState) {
    let targets = match fetch_targets(state).await {
        Ok(targets) => targets,
        Err(error) => {
            log::warn!("listing workspaces to fetch: {error}");
            return;
        }
    };
    let updates = fetch_repos(&state.git, targets).await;
    state.workspace_git.apply(&updates).await;
    state.out.repo_git_moved();
}

async fn fetch_targets(state: &AppState) -> Result<Vec<RepoFetchTarget>> {
    let mut by_repo: HashMap<String, RepoFetchTarget> = HashMap::new();
    for workspace in state.workspaces.live().await? {
        let worktree = workspace.worktree();
        if !worktree.is_dir() {
            continue;
        }
        by_repo
            .entry(workspace.repo_path.clone())
            .or_insert_with(|| RepoFetchTarget {
                repo_path: PathBuf::from(&workspace.repo_path),
                workspaces: Vec::new(),
            })
            .workspaces
            .push(WorkspaceFetchTarget {
                workspace_id: workspace.id,
                worktree_path: worktree,
                base: workspace.base,
            });
    }
    Ok(by_repo.into_values().collect())
}

struct BehindUpdate {
    workspace_id: String,
    behind: u32,
}

struct WorkspaceFetchTarget {
    workspace_id: String,
    worktree_path: PathBuf,
    base: String,
}

struct RepoFetchTarget {
    repo_path: PathBuf,
    workspaces: Vec<WorkspaceFetchTarget>,
}

/// One `git fetch` per repo (worktrees share an object store), then each workspace's behind
/// count. Repos fetch side by side: each has its own git queue, and one slow remote shouldn't
/// hold the others' counts back. A repo that can't fetch is skipped.
async fn fetch_repos(git: &Git, repos: Vec<RepoFetchTarget>) -> Vec<BehindUpdate> {
    let mut tasks = JoinSet::new();
    for repo in repos {
        let git = git.clone();
        tasks.spawn(async move { fetch_repo(&git, repo).await });
    }
    let mut updates = Vec::new();
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(repo_updates) => updates.extend(repo_updates),
            Err(error) => log::warn!("fetch task failed: {error}"),
        }
    }
    updates
}

async fn fetch_repo(git: &Git, repo: RepoFetchTarget) -> Vec<BehindUpdate> {
    if let Err(error) = git.fetch(&repo.repo_path).await {
        log::warn!("fetch {} failed: {error}", repo.repo_path.display());
        return Vec::new();
    }
    behind_counts(git, repo).await
}

/// Each workspace's behind count. Worktrees share the repo's refs, so each base's freshest ref
/// is picked once, and the branches checked out on it are counted in one `for-each-ref`. A
/// worktree with a detached `HEAD`, or a git too old for that, is counted on its own.
async fn behind_counts(git: &Git, repo: RepoFetchTarget) -> Vec<BehindUpdate> {
    let mut by_base: HashMap<String, Vec<WorkspaceFetchTarget>> = HashMap::new();
    for workspace in repo.workspaces {
        by_base
            .entry(workspace.base.clone())
            .or_default()
            .push(workspace);
    }
    let mut updates = Vec::new();
    for (base, workspaces) in by_base {
        let base_ref = match git.freshest_ref(&repo.repo_path, &base).await {
            Ok(base_ref) => base_ref,
            Err(error) => {
                log::warn!("behind counts against {base}: {error}");
                continue;
            }
        };
        let heads = tokio::task::spawn_blocking({
            let worktrees: Vec<PathBuf> = workspaces
                .iter()
                .map(|workspace| workspace.worktree_path.clone())
                .collect();
            move || {
                worktrees
                    .iter()
                    .map(|worktree| {
                        crate::git::checked_out_branch(worktree).filter(|b| !b.is_empty())
                    })
                    .collect::<Vec<_>>()
            }
        })
        .await
        .unwrap_or_default();
        let branches: Vec<String> = heads.iter().flatten().cloned().collect();
        let counted = match git
            .behind_counts(&repo.repo_path, &base_ref, &branches)
            .await
        {
            Ok(counted) => counted.unwrap_or_default(),
            Err(error) => {
                log::warn!("behind counts against {base_ref}: {error}");
                HashMap::new()
            }
        };
        for (index, workspace) in workspaces.into_iter().enumerate() {
            let head = heads.get(index).cloned().flatten();
            let behind = match head.and_then(|branch| counted.get(&branch).copied()) {
                Some(behind) => Ok(behind),
                None => {
                    git.rev_list_count(&workspace.worktree_path, &format!("HEAD..{base_ref}"))
                        .await
                }
            };
            match behind {
                Ok(behind) => updates.push(BehindUpdate {
                    workspace_id: workspace.workspace_id,
                    behind,
                }),
                Err(error) => log::warn!(
                    "behind count {} failed: {error}",
                    workspace.worktree_path.display()
                ),
            }
        }
    }
    updates
}

/// Adds the workspace's worktree on its branch, made from the latest base unless it already
/// exists.
pub async fn add_worktree(state: &AppState, workspace: &WorkspaceRecord) -> Result<()> {
    let repo = PathBuf::from(&workspace.repo_path);
    let worktree = workspace.worktree();
    // A worktree deleted outside Cormux stays registered with git, which then refuses to add one
    // at its path or check its branch out again.
    if let Err(error) = state.git.worktree_prune(&repo).await {
        log::warn!("pruning {}'s worktrees: {error}", repo.display());
    }
    // Continuing a PR reuses its branch: check it out (git tracks origin's copy when there is
    // no local one) rather than failing on `-b`.
    let exists = state
        .git
        .list_local_branches(&repo)
        .await?
        .contains(&workspace.branch)
        || state
            .git
            .remote_branch_exists(&repo, &workspace.branch)
            .await?;
    if exists {
        state
            .git
            .worktree_add_detached(&repo, &worktree, &workspace.branch)
            .await?;
    } else {
        let start = state.git.new_branch_base(&repo, &workspace.base).await?;
        state
            .git
            .worktree_add(&repo, &worktree, &workspace.branch, &start)
            .await?;
    }
    Ok(())
}

pub async fn refresh_stats(state: &AppState, workspace: &WorkspaceRecord) {
    let worktree = workspace.worktree();
    let behind = state.git.behind_count(&worktree, &workspace.base).await;
    state
        .workspace_git
        .patch(&workspace.id, |stats| {
            // A count git can't make leaves the last one standing rather than reading as none.
            match behind {
                Ok(behind) => stats.behind = behind,
                Err(error) => log::warn!("behind count for {}: {error}", workspace.id),
            }
        })
        .await;
}

/// The PR on record was the old branch's, so it is cleared. The switch shows in the thread and
/// the branch tag, so it raises no toast.
async fn on_branch_changed(
    state: &AppState,
    workspace: &WorkspaceRecord,
    branch: &str,
    change: BranchChange,
) -> Result<()> {
    let updated = state.workspaces.set_branch(&workspace.id, branch).await?;
    state.workspaces.set_pr(&workspace.id, None, None)?;
    refresh(state, &updated).await;
    record_in_own_thread(
        state,
        &workspace.id,
        TimelineStep::BranchSwitched {
            branch: branch.to_string(),
            change,
        },
    );
    Ok(())
}

/// Whether a workspace can have `name` as its branch at all: not its repo's default, which
/// stays in the repo checkout, and a name git takes. Refusals are `Error::Invalid`, worded for
/// the field the name was typed in.
pub fn check_branch_name(repo: &RepoRecord, name: &str) -> Result<()> {
    ensure_named(name)?;
    BranchHolds::of_repo(repo.clone()).ensure_not_default(name)?;
    ensure_ref_name(name)
}

fn ensure_named(name: &str) -> Result<()> {
    if name.trim().is_empty() {
        return Err(Error::Invalid(
            "Add a branch name, e.g. feat/oauth-login.".into(),
        ));
    }
    Ok(())
}

fn ensure_ref_name(name: &str) -> Result<()> {
    crate::git::validate_ref_name(name, "branch").map_err(|_| {
        Error::Invalid(
            "Use letters, numbers, dashes and slashes only, e.g. feat/oauth-login.".into(),
        )
    })
}

/// Whether `name` can be made as a new branch in `workspace`: a name a workspace can have,
/// that no branch in the repo has yet and no other live workspace uses.
pub async fn check_new_branch(
    state: &AppState,
    workspace: &WorkspaceRecord,
    name: &str,
) -> Result<()> {
    ensure_named(name)?;
    ensure_ref_name(name)?;
    let local = state.git.list_local_branches(&workspace.worktree()).await?;
    if name == workspace.base || local.iter().any(|branch| branch == name) {
        return Err(Error::Invalid(format!(
            "{name} already exists. Pick a new branch name."
        )));
    }
    let holds = BranchHolds::recorded(state, state.store.repo(&workspace.repo_id)?)?
        .seen_from(&workspace.id);
    if let Some(BranchHold::CheckedOutBy { .. }) = holds.of(name) {
        return Err(Error::Invalid(
            "Another workspace already uses this branch.".into(),
        ));
    }
    holds.ensure_not_default(name)
}

/// Every branch name a new workspace in the repo shouldn't draft: local and `origin`'s
/// branches, and those live workspaces (other than `except_workspace`) use.
pub async fn taken_branches(
    state: &AppState,
    repo_id: &str,
    repo_path: &Path,
    except_workspace: Option<&str>,
) -> Result<Vec<String>> {
    let mut taken = crate::repos::branch_names(state, repo_path).await?;
    let mut holds = BranchHolds::recorded(state, state.store.repo(repo_id)?)?;
    if let Some(workspace_id) = except_workspace {
        holds = holds.seen_from(workspace_id);
    }
    taken.extend(holds.checked_out_names().map(str::to_string));
    Ok(taken)
}

pub async fn switch_branch(state: &AppState, workspace_id: &str, branch: &str) -> Result<()> {
    let workspace = state.workspaces.get(workspace_id).await?;
    check_branch_name(&state.store.repo(&workspace.repo_id)?, branch)?;
    if workspace.branch == branch {
        return Ok(());
    }
    let change = BranchChange::CheckedOut {
        previous: workspace.branch.clone(),
    };
    move_branch(state, workspace_id, change, |worktree| async move {
        state.git.switch(&worktree, branch).await
    })
    .await
}

pub async fn create_branch(state: &AppState, workspace_id: &str, branch: &str) -> Result<()> {
    let branch = branch.trim();
    let workspace = state.workspaces.get(workspace_id).await?;
    check_new_branch(state, &workspace, branch).await?;
    let change = BranchChange::Created {
        previous: workspace.branch.clone(),
    };
    move_branch(state, workspace_id, change, |worktree| async move {
        state.git.switch_new_branch(&worktree, branch, "HEAD").await
    })
    .await
}

/// Renames the workspace's branch in place. Refused while it has a PR, which GitHub ties to
/// the old name: renaming here would leave the PR behind.
pub async fn rename_branch(state: &AppState, workspace_id: &str, branch: &str) -> Result<()> {
    let branch = branch.trim();
    let workspace = state.workspaces.get(workspace_id).await?;
    if branch == workspace.branch {
        return Ok(());
    }
    if let Some(number) = state.workspaces.pr_number(workspace_id).await? {
        return Err(Error::Invalid(format!(
            "This branch has PR #{number}, which would be left behind. Rename it on GitHub instead."
        )));
    }
    check_new_branch(state, &workspace, branch).await?;
    let change = BranchChange::Renamed {
        previous: workspace.branch.clone(),
    };
    move_branch(state, workspace_id, change, |worktree| async move {
        state.git.rename_current_branch(&worktree, branch).await
    })
    .await
}

/// One of Cormux's own branch moves, `op` run in the workspace's worktree: refused while the
/// branch is locked (see `Workspaces::branch_lock`) and kept from the branch watcher while it
/// runs. Whether `op` succeeds or not, the workspace then follows whatever it left checked out,
/// since a git or gh-stack command can move the branch and still fail. `op`'s error comes first.
pub async fn move_branch<T, Op>(
    state: &AppState,
    workspace_id: &str,
    change: BranchChange,
    op: impl FnOnce(PathBuf) -> Op,
) -> Result<T>
where
    Op: Future<Output = Result<T>>,
{
    state.workspaces.can_switch_branch(workspace_id).await?;
    let _moving = state.workspace_git.hold_branch(workspace_id);
    let worktree = state.workspaces.get(workspace_id).await?.worktree();
    let done = op(worktree).await;
    let adopted = adopt_checked_out_branch(state, workspace_id, change).await;
    let value = done?;
    adopted?;
    Ok(value)
}

/// Brings the workspace in line with the branch checked out in its worktree, and refreshes its
/// counts and diff.
async fn adopt_checked_out_branch(
    state: &AppState,
    workspace_id: &str,
    change: BranchChange,
) -> Result<()> {
    let workspace = state.workspaces.get(workspace_id).await?;
    let branch = state.git.current_branch(&workspace.worktree()).await?;
    // Empty while HEAD is detached (mid-rebase): the record keeps its branch.
    if !branch.is_empty() && branch != workspace.branch {
        return on_branch_changed(state, &workspace, &branch, change).await;
    }
    refresh(state, &workspace).await;
    Ok(())
}

async fn adopt_outside_checkouts(state: &AppState) {
    // Read before the records, so an operation that switched and recorded in between counts.
    let moves = state.workspace_git.branch_moves();
    let workspaces = match state.workspaces.live().await {
        Ok(workspaces) => workspaces,
        Err(error) => {
            log::warn!("branch watch: {error}");
            return;
        }
    };
    let settled: Vec<WorkspaceRecord> = workspaces
        .into_iter()
        .filter(|workspace| workspace.status.is_settled())
        .collect();
    // Several file reads per worktree: off the async workers, all in one go.
    let heads = tokio::task::spawn_blocking({
        let worktrees: Vec<PathBuf> = settled.iter().map(WorkspaceRecord::worktree).collect();
        move || {
            worktrees
                .iter()
                .map(|worktree| {
                    worktree
                        .exists()
                        .then(|| crate::git::checked_out_branch(worktree))
                })
                .collect::<Vec<_>>()
        }
    })
    .await
    .unwrap_or_default();
    for (workspace, head) in settled.into_iter().zip(heads) {
        // `None`: the worktree is gone.
        let Some(head) = head else {
            continue;
        };
        let worktree = workspace.worktree();
        let branch = match head {
            Some(branch) => branch,
            None => match state.git.current_branch(&worktree).await {
                Ok(branch) => branch,
                Err(_) => continue,
            },
        };
        if branch.is_empty() || branch == workspace.branch {
            continue;
        }
        // Checked after reading HEAD: a branch read mid-operation may be gone already.
        if state
            .workspace_git
            .branch_moved_since(&moves, &workspace.id)
        {
            continue;
        }
        let change = BranchChange::CheckedOutOutside {
            previous: workspace.branch.clone(),
        };
        if let Err(error) = on_branch_changed(state, &workspace, &branch, change).await {
            log::warn!(
                "branch watch: adopting {branch} in {}: {error}",
                workspace.id
            );
        }
    }
}

/// Merges the latest base in. A conflict backs the merge out and fails with its paths.
pub async fn pull(state: &AppState, workspace_id: &str) -> Result<()> {
    let workspace = state.workspaces.get(workspace_id).await?;
    let (base, branch) = (workspace.base.clone(), workspace.branch.clone());
    let worktree = workspace.worktree();
    // Counted now, after a fetch: the count the header shows can be minutes old.
    state.git.latest_base(&worktree, &base).await?;
    let behind = state.git.behind_count(&worktree, &base).await?;
    if behind == 0 {
        return Err(Error::Git(format!("already up to date with {base}")));
    }
    state.git.merge_base(&worktree, &base).await?;

    refresh(state, &workspace).await;
    record_in_own_thread(
        state,
        workspace_id,
        TimelineStep::CommitsPulled {
            count: behind,
            base: base.clone(),
            branch,
        },
    );
    toast(
        state,
        workspace_id,
        vec![
            ToastPart::text("Pulled "),
            ToastPart::code(behind.to_string()),
            ToastPart::text(format!(
                " commit{} from ",
                if behind == 1 { "" } else { "s" }
            )),
            ToastPart::code(&base),
        ],
    );
    Ok(())
}

/// After the worktree's commits moved: the workspace's counts and diff, and the repo's.
async fn refresh(state: &AppState, workspace: &WorkspaceRecord) {
    refresh_stats(state, workspace).await;
    refresh_diff(state, workspace).await;
    state.out.repo_git_moved();
}

async fn refresh_diff(state: &AppState, workspace: &WorkspaceRecord) {
    if let Err(error) = state
        .diffs
        .compute(&workspace.id, Path::new(&workspace.worktree_path))
        .await
    {
        log::warn!("diff refresh for {}: {error}", workspace.id);
    }
}

/// Git steps go in the workspace's own thread, its Lead.
pub fn record_in_own_thread(state: &AppState, workspace_id: &str, step: TimelineStep) {
    let recorded = state
        .store
        .own_thread(workspace_id)
        .and_then(|thread| match thread {
            Some(thread) => state.transcript.record_step(&thread.id, step).map(|_| ()),
            None => Ok(()),
        });
    if let Err(error) = recorded {
        log::warn!("recording a git step in {workspace_id}: {error}");
    }
}

fn toast(state: &AppState, workspace_id: &str, parts: Vec<ToastPart>) {
    state
        .out
        .toast_parts(ToastTone::Ok, parts, Some(workspace_id.to_string()));
}

pub mod commands {
    use serde::{Deserialize, Serialize};
    use specta::Type;
    use tauri::State;

    use crate::error::Result;
    use crate::state::AppState;

    #[derive(Debug, Clone, Serialize, Deserialize, Type)]
    #[serde(rename_all = "camelCase")]
    pub struct SwitchWorkspaceBranchInput {
        pub workspace_id: String,
        pub branch: String,
    }

    #[derive(Debug, Clone, Serialize, Deserialize, Type)]
    #[serde(rename_all = "camelCase")]
    pub struct CreateWorkspaceBranchInput {
        pub workspace_id: String,
        pub branch: String,
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn switch_workspace_branch(
        input: SwitchWorkspaceBranchInput,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::switch_branch(&state, &input.workspace_id, &input.branch).await
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn pull_workspace(workspace_id: String, state: State<'_, AppState>) -> Result<()> {
        super::pull(&state, &workspace_id).await
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn create_workspace_branch(
        input: CreateWorkspaceBranchInput,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::create_branch(&state, &input.workspace_id, &input.branch).await
    }

    #[tauri::command]
    #[specta::specta]
    pub async fn rename_workspace_branch(
        input: CreateWorkspaceBranchInput,
        state: State<'_, AppState>,
    ) -> Result<()> {
        super::rename_branch(&state, &input.workspace_id, &input.branch).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::fixtures::git;
    use crate::model::WorkspaceKind;
    use crate::shell_env::ShellEnv;
    use crate::store::types::{RepoRecord, WorkspaceRow};

    fn add_repo(state: &AppState, path: &Path) {
        state
            .store
            .upsert_repo(&RepoRecord {
                path: path.to_string_lossy().to_string(),
                name: "app".into(),
                ..crate::store::fixtures::repo("r1")
            })
            .unwrap();
    }

    /// A repo on `feat/a` with `f.txt` committed, its own checkout the worktree of a settled
    /// workspace `w` with PR #7.
    async fn workspace_in_a_repo(root: &Path) -> (AppState, PathBuf) {
        let repo = root.join("app");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("f.txt"), "base\n").unwrap();
        git(&repo, &["add", "f.txt"]);
        git(&repo, &["commit", "-q", "-m", "base"]);
        git(&repo, &["switch", "-q", "-c", "feat/a"]);
        let (state, _recording) = AppState::recorded(crate::paths::DataDir::new(root.join("data")));
        state
            .shell_env
            .replace(ShellEnv::from_vars([(
                "PATH".to_string(),
                "/usr/bin:/bin".to_string(),
            )]))
            .await;
        add_repo(&state, &repo);
        let row = WorkspaceRow::new(
            WorkspaceKind::Lead,
            "w",
            "r1",
            "Work",
            "feat/a",
            "main",
            repo.to_string_lossy(),
        )
        .with_status(crate::model::WorkspaceLifecycle::Ready)
        .with_pr(7, None);
        state.store.insert_workspace(&row).unwrap();
        (state, repo)
    }

    /// A pull that conflicts backs its merge out: the worktree is never left mid-merge with
    /// nothing in the app saying so.
    #[tokio::test]
    async fn a_conflicting_pull_backs_its_merge_out() {
        let dir = tempfile::tempdir().unwrap();
        let (state, repo) = workspace_in_a_repo(dir.path()).await;
        git(&repo, &["switch", "-q", "main"]);
        std::fs::write(repo.join("f.txt"), "main\n").unwrap();
        git(&repo, &["commit", "-q", "-am", "main"]);
        git(&repo, &["switch", "-q", "feat/a"]);
        std::fs::write(repo.join("f.txt"), "feat\n").unwrap();
        git(&repo, &["commit", "-q", "-am", "feat"]);

        let error = pull(&state, "w").await.unwrap_err();

        assert!(
            matches!(&error, Error::GitConflict { paths } if paths == &["f.txt"]),
            "{error:?}"
        );
        assert!(!repo.join(".git/MERGE_HEAD").exists());
        assert_eq!(
            std::fs::read_to_string(repo.join("f.txt")).unwrap(),
            "feat\n"
        );
    }

    /// Bug: the branch watcher took a branch a stack operation checked out for a moment as one
    /// checked out outside Cormux, recording a switch and dropping the workspace's PR.
    #[tokio::test]
    async fn the_branch_watcher_keeps_out_while_cormux_moves_a_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (state, repo) = workspace_in_a_repo(dir.path()).await;
        git(&repo, &["branch", "feat/b"]);
        let pr = |state: &AppState| state.store.workspace_by_id("w").unwrap().unwrap().pr_number;

        let moving = state.workspace_git.hold_branch("w");
        git(&repo, &["switch", "-q", "feat/b"]);
        adopt_outside_checkouts(&state).await;
        assert_eq!(state.workspaces.get("w").await.unwrap().branch, "feat/a");
        assert_eq!(pr(&state), Some(7));
        git(&repo, &["switch", "-q", "feat/a"]);
        drop(moving);

        git(&repo, &["switch", "-q", "feat/b"]);
        adopt_outside_checkouts(&state).await;
        assert_eq!(state.workspaces.get("w").await.unwrap().branch, "feat/b");
        assert_eq!(pr(&state), None);
    }

    /// The branch watcher read every worktree's `HEAD` and both tables every 3 seconds, window
    /// focused or not. In the background it now looks every 30, and at once on focus.
    #[tokio::test(start_paused = true)]
    async fn the_branch_watcher_slows_down_in_the_background() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let dir = tempfile::tempdir().unwrap();
        let (state, _repo) = workspace_in_a_repo(dir.path()).await;
        let focused = Arc::new(AtomicBool::new(false));
        let passes = |state: &AppState| state.workspace_git.watch_passes.load(Ordering::SeqCst);
        tokio::spawn(watch_branches(state.clone(), {
            let focused = focused.clone();
            move || focused.load(Ordering::SeqCst)
        }));
        tokio::time::sleep(Duration::from_secs(61)).await;
        assert_eq!(passes(&state), 2, "every 30s in the background");

        focused.store(true, Ordering::SeqCst);
        state.workspace_git.window_focused();
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(passes(&state), 3, "a focus looks at once");
        let before = passes(&state);
        tokio::time::sleep(Duration::from_secs(9) + Duration::from_millis(1)).await;
        assert_eq!(passes(&state) - before, 3, "every 3s while focused");
    }

    /// Bug: turning the runner on left a background watcher asleep for the rest of its 30s, so
    /// a phone could see a branch up to half a minute late.
    #[tokio::test(start_paused = true)]
    async fn the_runner_coming_on_wakes_a_sleeping_branch_watcher() {
        use std::sync::atomic::Ordering;
        let dir = tempfile::tempdir().unwrap();
        let (state, _repo) = workspace_in_a_repo(dir.path()).await;
        let passes = |state: &AppState| state.workspace_git.watch_passes.load(Ordering::SeqCst);
        tokio::spawn(watch_branches(state.clone(), || false));
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(passes(&state), 0);

        state.remote.set_on(true);
        tokio::time::sleep(Duration::from_millis(1)).await;
        assert_eq!(passes(&state), 1, "looks as the runner comes on");
        let before = passes(&state);
        tokio::time::sleep(Duration::from_secs(9) + Duration::from_millis(1)).await;
        assert_eq!(passes(&state) - before, 3, "then every 3s");
    }

    /// Bug: with the window in the background (say on a second display) and the runner off,
    /// a `git switch` in a terminal updated the open workspace's diff at once but its header's
    /// branch, PR and stack only on the branch watcher's next 30s pass. The diff watcher now
    /// wakes the branch watcher when the worktree's own `HEAD` moves.
    #[tokio::test]
    async fn an_outside_checkout_in_the_open_workspace_is_adopted_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (state, repo) = workspace_in_a_repo(dir.path()).await;
        git(&repo, &["branch", "feat/b"]);
        tokio::spawn(watch_branches(state.clone(), || false));
        state.diffs.watch("w", &repo).unwrap();
        let _subscription = state.diffs.subscribe("w");
        tokio::time::sleep(Duration::from_millis(500)).await;

        git(&repo, &["switch", "-q", "feat/b"]);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while state.workspaces.get("w").await.unwrap().branch != "feat/b" {
            assert!(
                tokio::time::Instant::now() < deadline,
                "still on feat/a 10s after the switch"
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test]
    async fn the_header_renames_a_branch_in_place_unless_it_has_a_pr() {
        let dir = tempfile::tempdir().unwrap();
        let (state, repo) = workspace_in_a_repo(dir.path()).await;

        let refused = rename_branch(&state, "w", "feat/renamed").await;
        assert!(matches!(refused, Err(Error::Invalid(_))), "{refused:?}");
        assert_eq!(state.workspaces.get("w").await.unwrap().branch, "feat/a");

        state.workspaces.set_pr("w", None, None).unwrap();
        let taken = rename_branch(&state, "w", "main").await;
        assert!(matches!(taken, Err(Error::Invalid(_))), "{taken:?}");

        rename_branch(&state, "w", " feat/renamed ").await.unwrap();
        assert_eq!(
            state.workspaces.get("w").await.unwrap().branch,
            "feat/renamed"
        );
        assert_eq!(
            crate::git::checked_out_branch(&repo).as_deref(),
            Some("feat/renamed")
        );
    }

    /// The background fetch used to throw its counts away, so they only moved on focus.
    #[tokio::test]
    async fn a_background_fetch_updates_how_far_each_workspace_is_behind() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q", "--bare", "-b", "main", "origin.git"]);
        git(root, &["clone", "-q", "origin.git", "seed"]);
        let seed = root.join("seed");
        git(&seed, &["commit", "-q", "--allow-empty", "-m", "one"]);
        git(&seed, &["push", "-q", "origin", "HEAD:main"]);
        git(root, &["clone", "-q", "origin.git", "app"]);
        let app = root.join("app");
        let worktree = root.join("wt");
        git(
            &app,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat/x",
                &worktree.to_string_lossy(),
                "origin/main",
            ],
        );
        git(&seed, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git(&seed, &["push", "-q", "origin", "HEAD:main"]);

        let (state, _recording) = AppState::recorded(crate::paths::DataDir::new(root.join("data")));
        state
            .shell_env
            .replace(ShellEnv::from_vars([(
                "PATH".to_string(),
                "/usr/bin:/bin".to_string(),
            )]))
            .await;
        add_repo(&state, &app);
        state
            .store
            .insert_workspace(&WorkspaceRow::new(
                WorkspaceKind::Lead,
                "w",
                "r1",
                "Work",
                "feat/x",
                "main",
                worktree.to_string_lossy(),
            ))
            .unwrap();

        let before = state.git.spawns();
        tokio::join!(fetch_all(&state), fetch_all(&state));
        let one_fetch = state.git.spawns() - before;
        let before = state.git.spawns();
        fetch_all(&state).await;
        // Bug: launch's timer and first focus each fetched every repo, side by side.
        assert_eq!(
            one_fetch,
            state.git.spawns() - before,
            "two at once ran once"
        );

        let runtime = state.workspace_git.snapshot(&["w".to_string()]).await;
        assert_eq!(runtime[0].behind, 1);
    }

    /// Bugs: the header's new branch took a name another workspace uses, and the stack's took
    /// the repo's default branch when the workspace was based on another. Both now share one
    /// check, worded for the field.
    #[tokio::test]
    async fn a_new_branch_name_is_checked_the_same_way_everywhere() {
        let (state, _recording) =
            AppState::recorded(crate::paths::DataDir::new(std::env::temp_dir()));
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        git(repo, &["init", "-q", "-b", "main"]);
        git(repo, &["commit", "-q", "--allow-empty", "-m", "a"]);
        git(repo, &["branch", "feat/old"]);
        state
            .store
            .upsert_repo(&RepoRecord {
                default_branch: "trunk".into(),
                ..crate::store::fixtures::repo("r1")
            })
            .unwrap();
        for (id, branch) in [("w1", "feat/a"), ("w2", "feat/b")] {
            let row = WorkspaceRow {
                branch: branch.into(),
                base: "main".into(),
                worktree_path: repo.to_string_lossy().into(),
                ..crate::store::fixtures::workspace(id, crate::model::WorkspaceLifecycle::Idle)
            };
            state.store.insert_workspace(&row).unwrap();
        }
        let record = state.workspaces.get("w1").await.unwrap();

        for (name, refusal) in [
            ("", "Add a branch name"),
            ("bad name", "Use letters, numbers, dashes and slashes only"),
            ("main", "main already exists"),
            ("feat/old", "feat/old already exists"),
            ("feat/b", "Another workspace already uses this branch"),
            ("trunk", "the default branch"),
        ] {
            let error = check_new_branch(&state, &record, name).await.unwrap_err();
            assert!(
                matches!(&error, Error::Invalid(text) if text.contains(refusal)),
                "{name:?}: {error}"
            );
        }
        check_new_branch(&state, &record, "feat/new").await.unwrap();

        let error = create_branch(&state, "w1", "feat/b").await.unwrap_err();
        assert!(matches!(error, Error::Invalid(_)), "{error}");
    }

    /// Bug: a behind count git couldn't make read as 0, so the header said the branch was up to
    /// date with its base.
    #[tokio::test]
    async fn a_behind_count_git_cant_make_keeps_the_last_one() {
        let root = tempfile::tempdir().unwrap();
        let (state, repo) = workspace_in_a_repo(root.path()).await;
        git(&repo, &["switch", "-q", "main"]);
        std::fs::write(repo.join("g.txt"), "later\n").unwrap();
        git(&repo, &["add", "g.txt"]);
        git(&repo, &["commit", "-q", "-m", "later"]);
        git(&repo, &["switch", "-q", "feat/a"]);
        let record = state.workspaces.get("w").await.unwrap();
        let behind = |state: AppState| async move {
            state.workspace_git.snapshot(&["w".to_string()]).await[0].behind
        };

        refresh_stats(&state, &record).await;
        assert_eq!(behind(state.clone()).await, 1);

        std::fs::remove_dir_all(repo.join(".git")).unwrap();
        refresh_stats(&state, &record).await;
        assert_eq!(behind(state.clone()).await, 1);
    }

    /// A repo whose `main` (and `origin/main`) is two commits past where worktrees `feat/1`…`feat/n` started, one
    /// more worktree detached there, and a `feat/ahead` with main merged in.
    fn repo_with_worktrees(root: &Path, n: usize) -> RepoFetchTarget {
        let repo = root.join("repo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-qb", "main"]);
        fetch_commit(&repo, "one.txt");
        let target = |id: String, path: PathBuf| WorkspaceFetchTarget {
            workspace_id: id,
            worktree_path: path,
            base: "main".into(),
        };
        let mut workspaces = Vec::new();
        for i in 0..n {
            let tree = root.join(format!("wt{i}"));
            let branch = format!("feat/{i}");
            git(
                &repo,
                &["worktree", "add", "-qb", &branch, &tree.to_string_lossy()],
            );
            workspaces.push(target(format!("w{i}"), tree));
        }
        let detached = root.join("detached");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                &detached.to_string_lossy(),
            ],
        );
        workspaces.push(target("detached".into(), detached));
        fetch_commit(&repo, "two.txt");
        fetch_commit(&repo, "three.txt");
        // As a fetch leaves it: origin's main where the local one is.
        git(&repo, &["update-ref", "refs/remotes/origin/main", "main"]);
        let ahead = root.join("ahead");
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-qb",
                "feat/ahead",
                &ahead.to_string_lossy(),
            ],
        );
        workspaces.push(target("ahead".into(), ahead));
        RepoFetchTarget {
            repo_path: repo,
            workspaces,
        }
    }

    fn sorted_counts(updates: &[BehindUpdate]) -> Vec<(String, u32)> {
        let mut counts: Vec<_> = updates
            .iter()
            .map(|update| (update.workspace_id.clone(), update.behind))
            .collect();
        counts.sort();
        counts
    }

    /// Bug: each workspace's behind count was four git processes of its own, and its base's
    /// freshest ref was worked out again for every one. Now each base's is worked out once and
    /// the branches on it are counted in one `for-each-ref`.
    #[tokio::test]
    async fn behind_counts_are_made_in_one_go_per_repo() {
        let dir = tempfile::tempdir().unwrap();
        let target = repo_with_worktrees(dir.path(), 5);
        let git = crate::git::fixtures::client();

        let mut one_by_one = Vec::new();
        for workspace in &target.workspaces {
            one_by_one.push(BehindUpdate {
                workspace_id: workspace.workspace_id.clone(),
                behind: git
                    .behind_count(&workspace.worktree_path, &workspace.base)
                    .await
                    .unwrap(),
            });
        }
        let before = git.spawns();
        assert_eq!(before, 4 * 7);

        let updates = behind_counts(&git, target).await;
        let expected: Vec<(String, u32)> = (0..5)
            .map(|i| (format!("w{i}"), 2))
            .chain([("ahead".into(), 0), ("detached".into(), 2)])
            .collect::<std::collections::BTreeMap<_, _>>()
            .into_iter()
            .collect();
        assert_eq!(sorted_counts(&updates), expected);
        assert_eq!(sorted_counts(&one_by_one), expected);
        // The freshest ref (3), one for-each-ref, and a count for the detached worktree.
        assert_eq!(git.spawns() - before, 5);
    }

    /// A git from before 2.41 has no `%(ahead-behind)`; each worktree is counted on its own then.
    #[tokio::test]
    async fn behind_counts_fall_back_on_a_git_without_ahead_behind() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = repo_with_worktrees(dir.path(), 2);
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let real = String::from_utf8(
            std::process::Command::new("/bin/sh")
                .args(["-c", "command -v git"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        std::fs::write(
            bin.join("git"),
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in *ahead-behind*) echo \"fatal: unknown field name: ahead-behind:x\" >&2; exit 128;; esac; done\nexec {} \"$@\"\n",
                real.trim()
            ),
        )
        .unwrap();
        std::fs::set_permissions(bin.join("git"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let old_git = Git::new(crate::shell_env::SharedEnv::loaded(ShellEnv::from_vars([
            ("PATH".to_string(), path),
        ])));

        let updates = behind_counts(&old_git, target).await;
        assert_eq!(
            sorted_counts(&updates),
            [
                ("ahead".to_string(), 0),
                ("detached".into(), 2),
                ("w0".into(), 2),
                ("w1".into(), 2),
            ]
        );
    }

    fn fetch_commit(repo: &Path, file: &str) {
        std::fs::write(repo.join(file), "x\n").unwrap();
        git(repo, &["add", file]);
        git(repo, &["commit", "-qm", file]);
    }

    #[tokio::test]
    async fn a_fetch_recounts_each_repo_and_skips_one_it_cannot_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let origin = dir.path().join("origin");
        std::fs::create_dir(&origin).unwrap();
        git(&origin, &["init", "-qb", "main"]);
        fetch_commit(&origin, "one.txt");
        git(dir.path(), &["clone", "-q", "origin", "clone"]);
        let clone = dir.path().join("clone");
        fetch_commit(&origin, "landed.txt");
        let broken = dir.path().join("broken");
        git(dir.path(), &["clone", "-q", "origin", "broken"]);
        git(&broken, &["remote", "set-url", "origin", "/nowhere"]);

        let target = |path: &Path, id: &str| RepoFetchTarget {
            repo_path: path.to_path_buf(),
            workspaces: vec![WorkspaceFetchTarget {
                workspace_id: id.into(),
                worktree_path: path.to_path_buf(),
                base: "main".into(),
            }],
        };
        let git = crate::git::fixtures::client();
        let updates = fetch_repos(&git, vec![target(&clone, "w1"), target(&broken, "w2")]).await;
        let counts: Vec<_> = updates
            .iter()
            .map(|update| (update.workspace_id.as_str(), update.behind))
            .collect();
        assert_eq!(counts, [("w1", 1)]);
    }
}
