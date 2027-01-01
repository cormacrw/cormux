use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ignore::gitignore::Gitignore;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use specta::Type;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::time::{Instant, sleep_until};

use crate::error::{Error, Result};
use crate::git::{FileStat, Git};

const DEBOUNCE: Duration = Duration::from_millis(300);
/// Worktrees recomputing at once, however many are open.
const MAX_CONCURRENT_REFRESHES: usize = 4;
/// A file's patch beyond this stops at the last whole hunk that fits.
const MAX_FILE_PATCH_BYTES: usize = 1024 * 1024;
const GENERATED_DIRS: [&str; 7] = [
    "node_modules",
    ".next",
    ".nuxt",
    ".svelte-kit",
    ".turbo",
    "__pycache__",
    ".venv",
];
const CARGO_OUTPUT: [&str; 6] = [
    "debug",
    "release",
    "doc",
    "tmp",
    "rust-analyzer",
    "CACHEDIR.TAG",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffHunk {
    pub header: String,
    pub body: String,
}

/// What happened to a file, as git reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
}

impl FileStatus {
    /// From a file's patch: git's extended header says whether it is new, gone or moved. Without
    /// a patch (one that couldn't be shown), only a rename is known.
    fn of(old_path: Option<&str>, patch: &str) -> Self {
        if old_path.is_some() {
            return Self::Renamed;
        }
        for line in patch.lines().skip(1) {
            if line.starts_with("@@") || line.starts_with("--- ") {
                break;
            }
            if line.starts_with("new file mode") {
                return Self::Added;
            }
            if line.starts_with("deleted file mode") {
                return Self::Deleted;
            }
        }
        Self::Modified
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    /// Where a renamed or moved file came from.
    pub old_path: Option<String>,
    pub status: FileStatus,
    pub added: u32,
    pub deleted: u32,
    pub hunks: Vec<DiffHunk>,
    /// Set when the patch was too big to send whole; `hunks` is the part that fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub truncated: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LineCounts {
    pub added: u32,
    pub deleted: u32,
}

impl LineCounts {
    fn of<'a>(stats: impl IntoIterator<Item = &'a FileStat>) -> Self {
        stats
            .into_iter()
            .fold(Self::default(), |counts, stat| Self {
                added: counts.added + stat.added,
                deleted: counts.deleted + stat.deleted,
            })
    }
}

/// Committed changes on `head` since it left `base` (`base...head`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DiffTarget {
    /// A branch, or `HEAD` for whatever the worktree has checked out.
    pub head: String,
    pub base: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeDiff {
    pub workspace_id: String,
    /// What the diff shows; `None` means uncommitted changes vs `HEAD`.
    pub target: Option<DiffTarget>,
    pub files: Vec<DiffFile>,
    /// Uncommitted changes vs `HEAD`, whatever `target` is.
    pub uncommitted: LineCounts,
}

struct Watched {
    path: PathBuf,
    _watcher: RecommendedWatcher,
}

/// Debounced diffs for the workspaces someone is looking at. Only a subscribed workspace has a
/// `notify` watcher or a stored diff, so background worktrees cost nothing here.
#[derive(Clone)]
pub struct LiveDiffEngine {
    git: Git,
    paths: Arc<Mutex<HashMap<String, PathBuf>>>,
    watched: Arc<Mutex<HashMap<String, Watched>>>,
    subscribers: Arc<Mutex<HashMap<String, usize>>>,
    latest: Arc<Mutex<HashMap<String, Arc<WorktreeDiff>>>>,
    /// Bumped whenever a stored diff actually changes.
    updates: Arc<watch::Sender<u64>>,
    /// Workspaces being recomputed, and whether another refresh came in meanwhile.
    in_flight: Arc<Mutex<HashMap<String, bool>>>,
    /// Absent: no choice made yet. `Some(None)`: explicitly uncommitted.
    diff_target: Arc<Mutex<HashMap<String, Option<DiffTarget>>>>,
    /// One compute at a time per workspace, so a slow one can't land after a newer one.
    computing: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    tx: mpsc::UnboundedSender<String>,
    rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<String>>>>,
    /// Told when a watched worktree's own `HEAD` moves (a checkout from a terminal), so the
    /// branch watcher can adopt the new branch now rather than on its next pass.
    head_moved: Arc<tokio::sync::Notify>,
}

pub struct DiffSubscription {
    engine: LiveDiffEngine,
    workspace_id: String,
}

impl Drop for DiffSubscription {
    fn drop(&mut self) {
        self.engine.unsubscribe(&self.workspace_id);
    }
}

impl LiveDiffEngine {
    pub fn new(git: Git) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            git,
            paths: Arc::new(Mutex::new(HashMap::new())),
            watched: Arc::new(Mutex::new(HashMap::new())),
            subscribers: Arc::new(Mutex::new(HashMap::new())),
            latest: Arc::new(Mutex::new(HashMap::new())),
            updates: Arc::new(watch::channel(0).0),
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            diff_target: Arc::new(Mutex::new(HashMap::new())),
            computing: Arc::new(Mutex::new(HashMap::new())),
            tx,
            rx: Arc::new(Mutex::new(Some(rx))),
            head_moved: Arc::default(),
        }
    }

    /// Returns once a watched worktree's `HEAD` moves (at once if one moved since the last call).
    pub async fn head_moved(&self) {
        self.head_moved.notified().await;
    }

    pub fn set_diff_target(&self, workspace_id: &str, target: Option<DiffTarget>) {
        self.diff_target
            .lock()
            .unwrap()
            .insert(workspace_id.to_string(), target);
    }

    pub fn diff_target(&self, workspace_id: &str) -> Option<DiffTarget> {
        self.diff_target
            .lock()
            .unwrap()
            .get(workspace_id)
            .cloned()
            .flatten()
    }

    /// Must run after a Tokio/Tauri runtime exists.
    pub fn start(&self) {
        let Some(rx) = self.rx.lock().unwrap().take() else {
            return;
        };
        self.spawn_debouncer(rx);
    }

    fn spawn_debouncer(&self, mut rx: mpsc::UnboundedReceiver<String>) {
        let engine = self.clone();
        tauri::async_runtime::spawn(async move {
            let limit = Arc::new(Semaphore::new(MAX_CONCURRENT_REFRESHES));
            let mut pending: HashMap<String, Instant> = HashMap::new();
            loop {
                let next = pending.values().min().map(|at| *at + DEBOUNCE);
                tokio::select! {
                    received = rx.recv() => {
                        let Some(id) = received else { return };
                        pending.insert(id, Instant::now());
                    }
                    () = sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {
                        pending.retain(|id, at| {
                            if at.elapsed() < DEBOUNCE {
                                return true;
                            }
                            engine.refresh(id, &limit);
                            false
                        });
                    }
                }
            }
        });
    }

    /// Recompute off the debounce loop, one at a time per workspace, so a slow repo holds up
    /// neither the others nor the events behind it.
    fn refresh(&self, workspace_id: &str, limit: &Arc<Semaphore>) {
        if !self.is_subscribed(workspace_id) {
            return;
        }
        {
            let mut in_flight = self.in_flight.lock().unwrap();
            if let Some(again) = in_flight.get_mut(workspace_id) {
                *again = true;
                return;
            }
            in_flight.insert(workspace_id.to_string(), false);
        }
        let engine = self.clone();
        let limit = limit.clone();
        let id = workspace_id.to_string();
        tauri::async_runtime::spawn(async move {
            if let Ok(_permit) = limit.acquire().await {
                let path = engine.paths.lock().unwrap().get(&id).cloned();
                if let Some(path) = path
                    && let Err(error) = engine.compute(&id, &path).await
                {
                    log::warn!("diff refresh failed: {error}");
                }
            }
            let again = engine.in_flight.lock().unwrap().remove(&id);
            if again == Some(true) {
                let _ = engine.tx.send(id);
            }
        });
    }

    /// Remember where a workspace lives. Nothing is watched until someone subscribes.
    pub fn watch(&self, workspace_id: &str, path: &Path) -> Result<()> {
        self.paths
            .lock()
            .unwrap()
            .insert(workspace_id.to_string(), path.to_path_buf());
        if self.is_subscribed(workspace_id) {
            self.start_watching(workspace_id, path)?;
        }
        Ok(())
    }

    /// Keep this workspace's diff live until the returned handle is dropped.
    pub fn subscribe(&self, workspace_id: &str) -> DiffSubscription {
        *self
            .subscribers
            .lock()
            .unwrap()
            .entry(workspace_id.to_string())
            .or_insert(0) += 1;
        let path = self.paths.lock().unwrap().get(workspace_id).cloned();
        if let Some(path) = path
            && let Err(error) = self.start_watching(workspace_id, &path)
        {
            log::warn!("diff watch for {workspace_id} failed: {error}");
        }
        DiffSubscription {
            engine: self.clone(),
            workspace_id: workspace_id.to_string(),
        }
    }

    fn unsubscribe(&self, workspace_id: &str) {
        {
            let mut subscribers = self.subscribers.lock().unwrap();
            let Some(count) = subscribers.get_mut(workspace_id) else {
                return;
            };
            *count -= 1;
            if *count > 0 {
                return;
            }
            subscribers.remove(workspace_id);
        }
        self.watched.lock().unwrap().remove(workspace_id);
        self.latest.lock().unwrap().remove(workspace_id);
    }

    fn is_subscribed(&self, workspace_id: &str) -> bool {
        self.subscribers.lock().unwrap().contains_key(workspace_id)
    }

    fn start_watching(&self, workspace_id: &str, path: &Path) -> Result<()> {
        if self
            .watched
            .lock()
            .unwrap()
            .get(workspace_id)
            .is_some_and(|item| item.path == path)
        {
            return Ok(());
        }
        let tx = self.tx.clone();
        let id = workspace_id.to_string();
        let root = path.to_path_buf();
        let canonical_root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let gitignore = gitignore_for(&root);
        // A commit only touches git's own files, which may live outside the
        // worktree (a linked worktree's are under the main repo's `.git`).
        let git_dirs = git_dirs(&root);
        let state_dirs = git_dirs.clone();
        let event_root = canonical_root.clone();
        let targets = self.diff_target.clone();
        let head_moved = self.head_moved.clone();
        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            let Ok(event) = result else {
                return;
            };
            let target = || targets.lock().unwrap().get(&id).cloned().flatten();
            if event
                .paths
                .iter()
                .any(|changed| moves_own_head(&state_dirs, changed))
            {
                head_moved.notify_one();
            }
            if event.paths.iter().any(|changed| {
                should_refresh(&root, changed, &gitignore)
                    || should_refresh(&event_root, changed, &gitignore)
                    || moves_git_state(&state_dirs, changed, target)
            }) {
                let _ = tx.send(id.clone());
            }
        })
        .map_err(|error| Error::Git(error.to_string()))?;
        watcher
            .watch(path, RecursiveMode::Recursive)
            .map_err(|error| Error::Git(format!("watching {}: {error}", path.display())))?;
        for dir in git_dirs
            .iter()
            .filter(|dir| !dir.starts_with(&canonical_root))
        {
            if let Err(error) = watcher.watch(dir, RecursiveMode::Recursive) {
                log::warn!("watching {} failed: {error}", dir.display());
            }
        }
        self.watched.lock().unwrap().insert(
            workspace_id.to_string(),
            Watched {
                path: path.to_path_buf(),
                _watcher: watcher,
            },
        );
        let _ = self.tx.send(workspace_id.to_string());
        Ok(())
    }

    pub fn unwatch(&self, workspace_id: &str) {
        self.paths.lock().unwrap().remove(workspace_id);
        self.watched.lock().unwrap().remove(workspace_id);
        self.latest.lock().unwrap().remove(workspace_id);
        self.diff_target.lock().unwrap().remove(workspace_id);
        self.computing.lock().unwrap().remove(workspace_id);
    }

    pub fn latest(&self, workspace_id: &str) -> Option<Arc<WorktreeDiff>> {
        self.latest.lock().unwrap().get(workspace_id).cloned()
    }

    /// Changes whenever any workspace's stored diff does.
    pub fn updates(&self) -> watch::Receiver<u64> {
        self.updates.subscribe()
    }

    /// The diff of what the workspace shows now, stored for its subscribers.
    pub async fn compute(&self, workspace_id: &str, path: &Path) -> Result<Arc<WorktreeDiff>> {
        let lock = self
            .computing
            .lock()
            .unwrap()
            .entry(workspace_id.to_string())
            .or_default()
            .clone();
        let _computing = lock.lock().await;
        let target = self.diff_target(workspace_id);
        let diff = Arc::new(compute_diff(&self.git, workspace_id, path, target.as_ref()).await?);
        self.publish(workspace_id, &diff);
        Ok(diff)
    }

    /// A diff for a target the workspace has since moved off isn't stored: it would replace the
    /// one asked for with one nobody wants any more.
    fn publish(&self, workspace_id: &str, diff: &Arc<WorktreeDiff>) {
        if !self.is_subscribed(workspace_id) || diff.target != self.diff_target(workspace_id) {
            return;
        }
        let mut latest = self.latest.lock().unwrap();
        if latest
            .get(workspace_id)
            .is_some_and(|last| **last == **diff)
        {
            return;
        }
        latest.insert(workspace_id.to_string(), Arc::clone(diff));
        drop(latest);
        self.updates.send_modify(|version| *version += 1);
    }
}

fn gitignore_for(root: &Path) -> Gitignore {
    let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
    let _ = builder.add(root.join(".gitignore"));
    builder.build().unwrap_or(Gitignore::empty())
}

/// Dependency and build output: churns constantly during installs and builds, and is ignored by
/// a `.gitignore` that may sit below the worktree root, where `gitignore_for` doesn't look.
fn is_generated_path(relative: &Path) -> bool {
    let mut parts = relative.components().map(|part| part.as_os_str());
    while let Some(part) = parts.next() {
        if part == "target" {
            // A folder merely named `target` can hold real source; cargo's has these inside.
            if parts
                .clone()
                .next()
                .is_some_and(|next| CARGO_OUTPUT.iter().any(|name| next == *name))
            {
                return true;
            }
        } else if GENERATED_DIRS.iter().any(|name| part == *name) {
            return true;
        }
    }
    false
}

fn should_refresh(root: &Path, path: &Path, gitignore: &Gitignore) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    if relative.as_os_str().is_empty() {
        return true;
    }
    if relative
        .components()
        .any(|component| component.as_os_str() == ".git")
        || is_generated_path(relative)
    {
        return false;
    }
    // Directories are checked as parents of their contents; a change to the directory itself
    // refreshes at worst once, which beats a stat on every event.
    !gitignore
        .matched_path_or_any_parents(relative, false)
        .is_ignore()
}

/// The worktree's git dir and, for a linked worktree, the shared one.
fn git_dirs(root: &Path) -> Vec<PathBuf> {
    let Some(git_dir) = crate::git::worktree_git_dir(root) else {
        return Vec::new();
    };
    let git_dir = git_dir.canonicalize().unwrap_or(git_dir);
    let mut dirs = vec![git_dir.clone()];
    if let Ok(common) = std::fs::read_to_string(git_dir.join("commondir")) {
        let common = git_dir.join(common.trim());
        dirs.push(common.canonicalize().unwrap_or(common));
    }
    dirs
}

/// Whether `path`, reported by the watcher, moved this worktree's own git state. The first dir
/// is the worktree's; the shared one's `HEAD` and index belong to the main checkout. A ref only
/// counts when the diff reads it: a commit in a sibling worktree moves a branch in the shared
/// refs, and shouldn't recompute this one's diff.
fn moves_own_head(git_dirs: &[PathBuf], path: &Path) -> bool {
    git_dirs
        .first()
        .and_then(|own| path.strip_prefix(own).ok())
        .is_some_and(|relative| relative == Path::new("HEAD"))
}

fn moves_git_state(
    git_dirs: &[PathBuf],
    path: &Path,
    target: impl Fn() -> Option<DiffTarget>,
) -> bool {
    let mut dirs = git_dirs.iter();
    let Some(own) = dirs.next() else {
        return false;
    };
    if let Ok(relative) = path.strip_prefix(own)
        && (relative == Path::new("HEAD") || relative == Path::new("index"))
    {
        return true;
    }
    let Some(relative) = std::iter::once(own)
        .chain(dirs)
        .find_map(|dir| path.strip_prefix(dir).ok())
        .filter(|relative| is_ref(relative))
    else {
        return false;
    };
    ref_matters(relative, own, &target())
}

/// Files that move `HEAD` or the index: commits, resets, checkouts, staging.
#[cfg(test)]
fn is_git_state(git_dir: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(git_dir) else {
        return false;
    };
    relative == Path::new("HEAD") || relative == Path::new("index") || is_ref(relative)
}

fn is_ref(relative: &Path) -> bool {
    relative == Path::new("packed-refs")
        || relative.starts_with("refs/heads")
        || relative.starts_with("refs/remotes")
}

/// Whether the diff reads the ref at `relative` (under a git dir): the branch checked out in the
/// worktree whose git dir is `own`, and a target's base (local or origin's) and head. Packed refs
/// could hold any of them, and a `HEAD` that can't be read could be on any branch.
fn ref_matters(relative: &Path, own: &Path, target: &Option<DiffTarget>) -> bool {
    if relative == Path::new("packed-refs") {
        return true;
    }
    let Some(branch) = std::fs::read_to_string(own.join("HEAD"))
        .ok()
        .and_then(|head| crate::git::parse_head(&head))
    else {
        return true;
    };
    let mut read = Vec::new();
    if !branch.is_empty() {
        read.push(format!("refs/heads/{branch}"));
    }
    if let Some(target) = target {
        read.push(format!("refs/heads/{}", target.base));
        read.push(format!("refs/remotes/origin/{}", target.base));
        if target.head != "HEAD" {
            read.push(format!("refs/heads/{}", target.head));
        }
    }
    read.iter().any(|name| relative == Path::new(name))
}

async fn compute_diff(
    git: &Git,
    workspace_id: &str,
    path: &Path,
    target: Option<&DiffTarget>,
) -> Result<WorktreeDiff> {
    // A new thread's worktree isn't there until setup makes it, and its panel asks before then.
    if !path.is_dir() {
        return Ok(WorktreeDiff {
            workspace_id: workspace_id.to_string(),
            target: target.cloned(),
            files: Vec::new(),
            uncommitted: LineCounts::default(),
        });
    }
    let range = match target {
        Some(target) => Some(format!(
            "{}...{}",
            git.freshest_ref(path, &target.base).await?,
            target.head
        )),
        None => None,
    };
    let (changes, uncommitted) = if let Some(range) = &range {
        let uncommitted = git.numstat(path).await.unwrap_or_default();
        let changes = git.range_changes(path, range).await?;
        (changes, LineCounts::of(&uncommitted))
    } else {
        let changes = git.uncommitted_changes(path, true).await?;
        let uncommitted = LineCounts::of(changes.iter().map(|(stat, _)| stat));
        (changes, uncommitted)
    };
    let files = changes
        .into_iter()
        .map(|(stat, patch)| {
            let (hunks, truncated) = capped_hunks(parse_hunks(&patch));
            DiffFile {
                status: FileStatus::of(stat.old_path.as_deref(), &patch),
                path: stat.path,
                old_path: stat.old_path,
                added: stat.added,
                deleted: stat.deleted,
                hunks,
                truncated: truncated.then_some(true),
            }
        })
        .collect();
    Ok(WorktreeDiff {
        workspace_id: workspace_id.to_string(),
        target: target.cloned(),
        files,
        uncommitted,
    })
}

fn capped_hunks(mut hunks: Vec<DiffHunk>) -> (Vec<DiffHunk>, bool) {
    let mut bytes = 0;
    let fits = hunks
        .iter()
        .take_while(|hunk| {
            bytes += hunk.header.len() + hunk.body.len();
            bytes <= MAX_FILE_PATCH_BYTES
        })
        .count();
    let truncated = fits < hunks.len();
    hunks.truncate(fits);
    (hunks, truncated)
}

pub fn parse_hunks(diff: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut current_header = String::new();
    let mut current_body = String::new();
    for line in diff.lines() {
        if line.starts_with("@@") {
            if !current_header.is_empty() {
                hunks.push(DiffHunk {
                    header: current_header,
                    body: current_body,
                });
                current_body = String::new();
            }
            current_header = line.to_string();
        } else if !current_header.is_empty() {
            current_body.push_str(line);
            current_body.push('\n');
        }
    }
    if !current_header.is_empty() {
        hunks.push(DiffHunk {
            header: current_header,
            body: current_body,
        });
    }
    hunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::fixtures;

    #[test]
    fn splits_unified_diff_into_hunks() {
        let diff = "diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n@@ -1,1 +1,2 @@\n hello\n+world\n";
        let hunks = parse_hunks(diff);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].header, "@@ -1,1 +1,2 @@");
        assert!(hunks[0].body.contains("+world"));
    }

    fn commit_file(repo: &Path, name: &str) {
        std::fs::write(repo.join(name), "one\ntwo\n").unwrap();
        fixtures::git(repo, &["add", name]);
        fixtures::git(repo, &["commit", "-q", "-m", name]);
    }

    /// A new thread's Changes panel asks before setup has made the worktree.
    #[tokio::test]
    async fn a_worktree_not_made_yet_has_no_changes() {
        let git = fixtures::client();
        let dir = tempfile::tempdir().unwrap();
        let target = DiffTarget {
            head: "HEAD".into(),
            base: "main".into(),
        };
        let diff = compute_diff(&git, "w", &dir.path().join("not-yet"), Some(&target))
            .await
            .unwrap();
        assert!(diff.files.is_empty());
        assert_eq!(diff.target, Some(target));
    }

    #[tokio::test]
    async fn a_branch_diffs_against_its_base_not_the_checkout() {
        let git = fixtures::client();
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let run = |args: &[&str]| {
            fixtures::git(repo, args);
        };
        run(&["init", "-q", "-b", "main"]);
        commit_file(repo, "base.txt");
        run(&["switch", "-q", "-c", "feat/a"]);
        commit_file(repo, "a.txt");
        run(&["switch", "-q", "-c", "feat/b"]);
        commit_file(repo, "b.txt");
        std::fs::write(repo.join("wip.txt"), "wip\n").unwrap();

        let paths = |diff: WorktreeDiff| -> Vec<String> {
            diff.files.into_iter().map(|file| file.path).collect()
        };
        let target = |head: &str, base: &str| DiffTarget {
            head: head.into(),
            base: base.into(),
        };
        let lower = compute_diff(&git, "w", repo, Some(&target("feat/a", "main")))
            .await
            .unwrap();
        assert_eq!(paths(lower), ["a.txt"]);
        let upper = compute_diff(&git, "w", repo, Some(&target("feat/b", "feat/a")))
            .await
            .unwrap();
        assert_eq!(paths(upper), ["b.txt"]);
        let uncommitted = compute_diff(&git, "w", repo, None).await.unwrap();
        assert_eq!(paths(uncommitted), ["wip.txt"]);

        // feat/a needs a rebase once main moves on without it.
        assert!(git.is_ancestor(repo, "main", "feat/a").await.unwrap());
        run(&["switch", "-q", "main"]);
        commit_file(repo, "later.txt");
        assert!(!git.is_ancestor(repo, "main", "feat/a").await.unwrap());
        assert!(git.is_ancestor(repo, "feat/a", "feat/b").await.unwrap());
    }

    /// Bug: computes for a quick retarget and back ran side by side, and the slower one, for the
    /// branch, landed last, so the panel showed the branch's files while set to uncommitted.
    #[test]
    fn a_diff_for_a_target_moved_off_is_not_stored() {
        let engine = LiveDiffEngine::new(fixtures::client());
        let _subscription = engine.subscribe("w");
        let diff = |target: Option<DiffTarget>| {
            Arc::new(WorktreeDiff {
                workspace_id: "w".into(),
                target,
                files: Vec::new(),
                uncommitted: LineCounts::default(),
            })
        };
        let branch = DiffTarget {
            head: "feat/a".into(),
            base: "main".into(),
        };

        engine.set_diff_target("w", None);
        engine.publish("w", &diff(None));
        engine.publish("w", &diff(Some(branch.clone())));
        assert_eq!(engine.latest("w").unwrap().target, None);

        engine.set_diff_target("w", Some(branch.clone()));
        engine.publish("w", &diff(Some(branch.clone())));
        assert_eq!(engine.latest("w").unwrap().target, Some(branch));
    }

    /// Bug: the UI guessed status from line counts, so a file only appended to read "Added" and
    /// Discard offered to delete it.
    #[tokio::test]
    async fn file_status_comes_from_git_not_line_counts() {
        let git = fixtures::client();
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let run = |args: &[&str]| {
            fixtures::git(repo, args);
        };
        run(&["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("grow.txt"), "one\n").unwrap();
        std::fs::write(repo.join("shrink.txt"), "one\ntwo\n").unwrap();
        std::fs::write(repo.join("gone.txt"), "bye\n").unwrap();
        std::fs::write(repo.join("move.txt"), "a\nb\nc\nd\n").unwrap();
        run(&["add", "-A"]);
        commit_file(repo, "base.txt");
        std::fs::write(repo.join("grow.txt"), "one\ntwo\n").unwrap();
        std::fs::write(repo.join("shrink.txt"), "one\n").unwrap();
        std::fs::remove_file(repo.join("gone.txt")).unwrap();
        std::fs::rename(repo.join("move.txt"), repo.join("moved.txt")).unwrap();
        std::fs::write(repo.join("new.txt"), "hi\n").unwrap();

        let diff = compute_diff(&git, "w", repo, None).await.unwrap();
        let mut statuses: Vec<_> = diff
            .files
            .iter()
            .map(|file| (file.path.as_str(), file.status))
            .collect();
        statuses.sort_by_key(|(path, _)| *path);
        assert_eq!(
            statuses,
            [
                ("gone.txt", FileStatus::Deleted),
                ("grow.txt", FileStatus::Modified),
                ("moved.txt", FileStatus::Renamed),
                ("new.txt", FileStatus::Added),
                ("shrink.txt", FileStatus::Modified),
            ]
        );
    }

    #[test]
    fn ignores_git_dir_and_gitignored_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join(".gitignore"), "dist/\n*.log\n").unwrap();
        let gitignore = gitignore_for(root);
        let refreshes = |path: &str| should_refresh(root, &root.join(path), &gitignore);
        assert!(!refreshes(".git/HEAD"));
        assert!(!refreshes("dist/deep/bundle.js"));
        assert!(!refreshes("debug.log"));
        assert!(!refreshes("node_modules/left-pad/index.js"));
        assert!(!refreshes("packages/app/node_modules/x/y.js"));
        assert!(!refreshes("src-tauri/target/debug/cormux"));
        assert!(refreshes("src/target/main.rs"));
        assert!(refreshes("src/main.rs"));
        // A path outside the root must not reach the matcher, which panics on one.
        assert!(!should_refresh(
            root,
            Path::new("/elsewhere/file.txt"),
            &gitignore
        ));
    }

    #[test]
    fn caps_a_files_patch_at_a_hunk_boundary() {
        let hunk = |bytes: usize| DiffHunk {
            header: "@@ -1 +1 @@".into(),
            body: "x".repeat(bytes),
        };
        let (kept, truncated) = capped_hunks(vec![hunk(10), hunk(20)]);
        assert_eq!((kept.len(), truncated), (2, false));
        let (kept, truncated) = capped_hunks(vec![hunk(10), hunk(MAX_FILE_PATCH_BYTES), hunk(10)]);
        assert_eq!((kept.len(), truncated), (1, true));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_subscribed_workspaces_are_diffed() {
        let engine = LiveDiffEngine::new(fixtures::client());
        engine.start();
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        fixtures::git(repo, &["init", "-q", "-b", "main"]);
        commit_file(repo, "a.txt");
        engine.watch("ws", repo).unwrap();
        engine.compute("ws", repo).await.unwrap();
        assert!(engine.latest("ws").is_none());

        let first = engine.subscribe("ws");
        let second = engine.subscribe("ws");
        let mut updates = engine.updates();
        tokio::time::timeout(Duration::from_secs(5), updates.changed())
            .await
            .unwrap()
            .unwrap();
        assert!(engine.latest("ws").is_some());

        drop(first);
        assert!(engine.latest("ws").is_some());
        drop(second);
        assert!(engine.latest("ws").is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_commit_in_a_linked_worktree_clears_the_counts() {
        let engine = LiveDiffEngine::new(fixtures::client());
        engine.start();
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let tree = dir.path().join("tree");
        std::fs::create_dir(&repo).unwrap();
        let git = fixtures::git;
        git(&repo, &["init", "-q", "-b", "main"]);
        commit_file(&repo, "a.txt");
        git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap()]);
        engine.watch("ws", &tree).unwrap();
        let _subscription = engine.subscribe("ws");

        let added =
            |engine: &LiveDiffEngine| engine.latest("ws").map(|diff| diff.uncommitted.added);
        let mut updates = engine.updates();
        let mut wait_for = async |want: u32| {
            let reached = tokio::time::timeout(Duration::from_secs(10), async {
                while added(&engine) != Some(want) {
                    updates.changed().await.unwrap();
                }
            })
            .await;
            assert!(
                reached.is_ok(),
                "uncommitted added never became {want}: {:?}",
                added(&engine)
            );
        };
        wait_for(0).await;
        std::fs::write(tree.join("b.txt"), "one\ntwo\n").unwrap();
        wait_for(2).await;
        git(&tree, &["add", "b.txt"]);
        git(&tree, &["commit", "-q", "-m", "b"]);
        wait_for(0).await;
    }

    #[test]
    fn refreshes_on_head_index_and_ref_changes() {
        let git_dir = Path::new("/repo/.git");
        assert!(is_git_state(git_dir, Path::new("/repo/.git/HEAD")));
        assert!(is_git_state(git_dir, Path::new("/repo/.git/index")));
        assert!(is_git_state(git_dir, Path::new("/repo/.git/refs/heads/a")));
        assert!(!is_git_state(git_dir, Path::new("/repo/.git/refs/tags/v1")));
        let dirs = [PathBuf::from("/repo/.git/worktrees/a"), git_dir.into()];
        assert!(moves_git_state(
            &dirs,
            Path::new("/repo/.git/worktrees/a/index"),
            || None
        ));
        // A HEAD that can't be read could be on any branch.
        assert!(moves_git_state(
            &dirs,
            Path::new("/repo/.git/refs/heads/a"),
            || None
        ));
        // The main checkout staging something changes nothing here.
        assert!(!moves_git_state(
            &dirs,
            Path::new("/repo/.git/index"),
            || None
        ));
        assert!(!is_git_state(
            git_dir,
            Path::new("/repo/.git/objects/ab/cd")
        ));
        assert!(!is_git_state(git_dir, Path::new("/repo/src/main.rs")));
    }

    #[test]
    fn only_the_refs_a_diff_reads_refresh_it() {
        let dir = tempfile::tempdir().unwrap();
        let common = dir.path().join(".git");
        let own = common.join("worktrees/a");
        std::fs::create_dir_all(&own).unwrap();
        std::fs::write(own.join("HEAD"), "ref: refs/heads/feat/a\n").unwrap();
        let dirs = [own.clone(), common.clone()];
        let moves = |path: &str, target: Option<DiffTarget>| {
            moves_git_state(&dirs, &common.join(path), || target.clone())
        };
        assert!(moves("refs/heads/feat/a", None), "its own branch");
        assert!(!moves("refs/heads/feat/b", None), "a sibling's branch");
        assert!(!moves("refs/remotes/origin/main", None));
        assert!(moves("packed-refs", None));
        let target = DiffTarget {
            head: "HEAD".into(),
            base: "main".into(),
        };
        assert!(moves("refs/heads/main", Some(target.clone())), "the base");
        assert!(moves("refs/remotes/origin/main", Some(target.clone())));
        assert!(!moves("refs/heads/feat/b", Some(target)));
        let stacked = DiffTarget {
            head: "feat/b".into(),
            base: "feat/a".into(),
        };
        assert!(moves("refs/heads/feat/b", Some(stacked)), "the head shown");
        std::fs::write(own.join("HEAD"), "0123abcd\n").unwrap();
        assert!(
            !moves("refs/heads/feat/a", None),
            "detached: no branch read"
        );
    }

    /// Bug: a commit in one worktree recomputed the diff of every other open worktree of the
    /// repo, since it moves a branch in the refs they share.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_commit_in_a_sibling_worktree_leaves_the_diff_alone() {
        let engine = LiveDiffEngine::new(fixtures::client());
        engine.start();
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let tree = dir.path().join("tree");
        let sibling = dir.path().join("sibling");
        std::fs::create_dir(&repo).unwrap();
        let git = fixtures::git;
        git(&repo, &["init", "-q", "-b", "main"]);
        commit_file(&repo, "a.txt");
        git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap()]);
        git(&repo, &["worktree", "add", "-q", sibling.to_str().unwrap()]);
        engine.watch("ws", &tree).unwrap();
        let _subscription = engine.subscribe("ws");
        let mut updates = engine.updates();
        tokio::time::timeout(Duration::from_secs(10), updates.changed())
            .await
            .unwrap()
            .unwrap();
        tokio::time::sleep(DEBOUNCE * 3).await;

        let before = engine.git.spawns();
        commit_file(&sibling, "b.txt");
        tokio::time::sleep(DEBOUNCE * 4).await;
        assert_eq!(engine.git.spawns(), before, "nothing recomputed");

        commit_file(&tree, "c.txt");
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while engine.git.spawns() == before && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(engine.git.spawns() > before, "its own commit recomputes");
    }

    #[test]
    fn finds_a_linked_worktrees_git_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let tree = dir.path().join("tree");
        std::fs::create_dir(&repo).unwrap();
        let run = fixtures::git;
        run(&repo, &["init", "-q", "-b", "main"]);
        commit_file(&repo, "a.txt");
        run(&repo, &["worktree", "add", "-q", tree.to_str().unwrap()]);
        let common = repo.join(".git").canonicalize().unwrap();
        assert_eq!(
            git_dirs(&tree),
            vec![common.join("worktrees/tree"), common.clone()]
        );
        assert_eq!(git_dirs(&repo), vec![common]);
    }
    /// Bug: each refresh's copy of the index was an APFS clone, which FSEvents reports as a
    /// change to the index itself, so a linked worktree's diff recomputed itself about twice a
    /// second with nothing changing.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_unchanged_worktree_is_not_recomputed() {
        let engine = LiveDiffEngine::new(fixtures::client());
        engine.start();
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        let tree = dir.path().join("tree");
        std::fs::create_dir(&repo).unwrap();
        fixtures::git(&repo, &["init", "-q", "-b", "main"]);
        commit_file(&repo, "a.txt");
        fixtures::git(&repo, &["worktree", "add", "-q", tree.to_str().unwrap()]);
        engine.watch("ws", &tree).unwrap();
        let _subscription = engine.subscribe("ws");
        tokio::time::sleep(Duration::from_secs(2)).await;
        let before = engine.git.spawns();
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(engine.git.spawns() - before, 0);
    }
}
