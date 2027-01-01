//! Real git repos for tests, driven by the `git` on PATH.

use std::path::Path;

use super::Git;
use crate::shell_env::{SharedEnv, ShellEnv};

/// Git with the test process's own environment, no login shell needed.
pub fn client() -> Git {
    Git::new(SharedEnv::loaded(ShellEnv::new()))
}

/// Runs `git` in `dir` with an identity to commit as and signing off, whatever this machine's
/// own config says, and returns what it printed. Panics with git's own words when it fails.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?} in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Makes `dir` a repo on `main` with one empty commit, and an identity of its own so the code
/// under test can commit there too.
pub fn init_repo(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.email", "cormux@test"]);
    git(dir, &["config", "user.name", "Cormux"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "init"]);
}

pub fn branch_exists(repo: &Path, branch: &str) -> bool {
    std::process::Command::new("git")
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("refs/heads/{branch}"))
        .current_dir(repo)
        .output()
        .unwrap()
        .status
        .success()
}
