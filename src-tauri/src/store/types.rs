use serde::{Deserialize, Serialize};
use specta::Type;

use crate::model::{ThreadRole, ThreadStatus, WorkspaceKind, WorkspaceLifecycle};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct RepoRecord {
    pub id: String,
    pub path: String,
    pub name: String,
    /// The branch workspaces start from and the checkout keeps: the one recorded, else
    /// [`crate::model::FALLBACK_DEFAULT_BRANCH`].
    pub default_branch: String,
    pub setup_commands: String,
    /// Folders cloned from the main checkout into each new worktree before setup, one per line.
    pub copy_paths: String,
    pub run_command: Option<String>,
    /// Running the app in one workspace stops it in the repo's other workspaces.
    pub single_instance: bool,
    /// The file in the media folder the repo shows as its thumbnail, picked in Settings; `None`
    /// shows its letter badge. A paired phone loads it from `/v1/media/<thumbnail>`.
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceRow {
    pub id: String,
    pub repo_id: String,
    pub name: String,
    pub branch: String,
    /// The branch the workspace is compared with and pulls from.
    pub base: String,
    pub worktree_path: String,
    pub status: WorkspaceLifecycle,
    /// Unix milliseconds.
    pub created_at_ms: i64,
    /// What the workspace's Lead shows above its thread, written by Cormux when setup is done.
    pub summary: Option<String>,
    pub summary_at: Option<String>,
    pub kind: WorkspaceKind,
    pub pr_number: Option<i64>,
    pub pr_html_url: Option<String>,
    pub archived_at: Option<String>,
    /// The workspace's own run command, which Run starts instead of the repo's.
    pub run_command: Option<String>,
    /// The pull request GitHub merged from `branch`, once Cormux has seen it merge.
    pub merged_pr_number: Option<i64>,
}

impl WorkspaceRow {
    /// A workspace about to be provisioned.
    pub fn new(
        kind: WorkspaceKind,
        id: impl Into<String>,
        repo_id: impl Into<String>,
        name: impl Into<String>,
        branch: impl Into<String>,
        base: impl Into<String>,
        worktree_path: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            repo_id: repo_id.into(),
            name: name.into(),
            branch: branch.into(),
            base: base.into(),
            worktree_path: worktree_path.into(),
            status: WorkspaceLifecycle::Provisioning,
            created_at_ms: 0,
            summary: None,
            summary_at: None,
            kind,
            pr_number: None,
            pr_html_url: None,
            archived_at: None,
            run_command: None,
            merged_pr_number: None,
        }
    }

    #[cfg(test)]
    pub fn with_status(self, status: WorkspaceLifecycle) -> Self {
        Self { status, ..self }
    }

    pub fn with_pr(self, number: i64, html_url: Option<String>) -> Self {
        Self {
            pr_number: Some(number),
            pr_html_url: html_url,
            ..self
        }
    }
}

/// The model and effort a new thread starts on; `None` leaves the engine's default.
#[derive(Debug, Clone, Default)]
pub struct ThreadPicks {
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// The thread that asked for a new one through `create_thread`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedBy {
    pub thread_id: String,
    /// Listed under its starter and reporting to it, rather than a thread of its own.
    pub sub_thread: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ThreadRow {
    pub id: String,
    pub workspace_id: String,
    /// Display text. What the thread does is its `role`.
    pub title: String,
    /// The workspace's own Lead or Reviewer; none for any other thread.
    pub role: Option<ThreadRole>,
    pub engine: String,
    pub session_id: Option<String>,
    pub status: ThreadStatus,
    pub used_tokens: Option<i64>,
    pub context_size: Option<i64>,
    pub cost_usd: Option<f64>,
    /// Kept to read but can't be continued: a workspace's older thread, or a scratch's.
    pub retired: bool,
    /// The thread this one is a sub-thread of, which it reports to.
    pub parent_thread_id: Option<String>,
    /// The thread that started this one through `create_thread`, as a sub-thread or not.
    pub started_by_thread_id: Option<String>,
}

impl ThreadRow {
    /// A workspace's own thread, waiting for its workspace to be provisioned.
    pub fn new(
        id: impl Into<String>,
        workspace_id: impl Into<String>,
        role: ThreadRole,
        engine: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            workspace_id: workspace_id.into(),
            title: role.title().into(),
            role: Some(role),
            engine: engine.into(),
            session_id: None,
            status: ThreadStatus::Provisioning,
            used_tokens: None,
            context_size: None,
            cost_usd: None,
            retired: false,
            parent_thread_id: None,
            started_by_thread_id: None,
        }
    }

    /// Could be its workspace's own thread, the Lead or Reviewer it still talks to: a role, not
    /// retired. Which one is [`own_threads`]'s to say.
    pub fn is_own(&self) -> bool {
        self.role.is_some() && !self.retired
    }

    /// Records the thread that started this one, as its sub-thread or as a thread of its own.
    pub fn started_by(mut self, starter: Option<StartedBy>) -> Self {
        if let Some(starter) = starter {
            self.parent_thread_id = starter.sub_thread.then(|| starter.thread_id.clone());
            self.started_by_thread_id = Some(starter.thread_id);
        }
        self
    }

    #[cfg(test)]
    pub fn with_status(self, status: ThreadStatus) -> Self {
        Self { status, ..self }
    }
}

/// Each workspace's own thread among `threads`, which come in creation order: the first that
/// [`ThreadRow::is_own`].
pub fn own_threads(threads: &[ThreadRow]) -> Vec<&ThreadRow> {
    let mut seen = std::collections::HashSet::new();
    threads
        .iter()
        .filter(|thread| thread.is_own() && seen.insert(thread.workspace_id.as_str()))
        .collect()
}
