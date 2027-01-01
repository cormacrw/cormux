//! Folders copied from a repo's main checkout into each new worktree before its setup runs, so
//! setup finds what an install or build already left there and has little left to do. Cormux
//! knows nothing about what's in them: the repo's settings name the folders. Each is a clone
//! (APFS copy-on-write), which is quick and takes no space until a file in it changes.

use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

use crate::error::{Error, Result};

/// A repo's folders to copy, one per line; blank lines and `#` comments are skipped, as in
/// setup commands.
pub fn parse(raw: &str) -> Vec<&str> {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// A folder inside the checkout, named from its root: nothing absolute and nothing that
/// climbs out with `..`, since the copy lands at the same place in the worktree.
fn inside(line: &str) -> std::result::Result<PathBuf, String> {
    let path = Path::new(line.trim_end_matches('/'));
    let plain = path
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    let named = path
        .components()
        .any(|part| matches!(part, Component::Normal(_)));
    if !plain || !named {
        return Err(format!(
            "“{line}” isn't a folder inside the repo. Name it from the repo's root, like node_modules."
        ));
    }
    Ok(path.to_path_buf())
}

/// The first line that can't be copied, as the error Settings shows.
pub fn check(raw: &str) -> Result<()> {
    for line in parse(raw) {
        inside(line).map_err(Error::Workspace)?;
    }
    Ok(())
}

/// How copying one folder went.
#[derive(Debug, PartialEq, Eq)]
pub enum Copied {
    Cloned(Duration),
    /// The worktree has it already: git checked it out, or an earlier setup copied it.
    AlreadyThere,
    NotInCheckout,
    Failed(String),
}

impl Copied {
    /// A line for the Output tab.
    pub fn describe(&self, folder: &str) -> String {
        match self {
            Self::Cloned(took) => format!(
                "Copied {folder} from the main checkout in {:.1}s",
                took.as_secs_f32()
            ),
            Self::AlreadyThere => format!("Kept {folder}: the worktree already has it"),
            Self::NotInCheckout => format!("Skipped {folder}: the main checkout doesn't have it"),
            Self::Failed(why) => format!("Couldn't copy {folder}, setup carries on: {why}"),
        }
    }
}

/// Copies each folder of `raw` from `checkout` into `worktree`. Blocking: one clone can take
/// a moment for a big folder. A folder that can't be copied is only reported, since setup
/// makes anything missing the slow way.
pub fn copy_all(checkout: &Path, worktree: &Path, raw: &str) -> Vec<(String, Copied)> {
    parse(raw)
        .into_iter()
        .map(|line| {
            let copied = match inside(line) {
                Ok(folder) => copy_one(&checkout.join(&folder), &worktree.join(&folder)),
                Err(why) => Copied::Failed(why),
            };
            (line.to_string(), copied)
        })
        .collect()
}

fn copy_one(from: &Path, to: &Path) -> Copied {
    if to.symlink_metadata().is_ok() {
        return Copied::AlreadyThere;
    }
    if from.symlink_metadata().is_err() {
        return Copied::NotInCheckout;
    }
    if let Some(parent) = to.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        return Copied::Failed(error.to_string());
    }
    let started = Instant::now();
    match clone(from, to) {
        Ok(()) => Copied::Cloned(started.elapsed()),
        Err(error) => Copied::Failed(error),
    }
}

#[cfg(target_os = "macos")]
fn clone(from: &Path, to: &Path) -> std::result::Result<(), String> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    /// A symlink is cloned as the link, not what it points to.
    const CLONE_NOFOLLOW: u32 = 0x0001;
    let path = |path: &Path| CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string());
    let (from, to) = (path(from)?, path(to)?);
    // SAFETY: both are NUL-terminated paths that outlive the call.
    if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), CLONE_NOFOLLOW) } == 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    Err(match error.raw_os_error() {
        Some(libc::EXDEV) => "the worktree is on another disk from the main checkout".into(),
        Some(libc::ENOTSUP) => "this disk can't clone files (it isn't APFS)".into(),
        _ => error.to_string(),
    })
}

#[cfg(not(target_os = "macos"))]
fn clone(_from: &Path, _to: &Path) -> std::result::Result<(), String> {
    Err("cloning folders needs macOS".into())
}

/// Folders worth offering: what git ignores in the main checkout, less any that break when
/// moved or hold other checkouts. A Python virtualenv breaks, since its scripts name the
/// checkout they were made in; a folder of worktrees would copy every one of them.
pub fn suggestions(checkout: &Path, ignored: Vec<String>) -> Vec<String> {
    ignored
        .into_iter()
        .filter(|folder| {
            let path = checkout.join(folder);
            !path.join("pyvenv.cfg").exists() && !holds_checkout(&path)
        })
        .collect()
}

/// A `.git` in the folder or one level down.
fn holds_checkout(folder: &Path) -> bool {
    folder.join(".git").exists()
        || std::fs::read_dir(folder).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.path().join(".git").exists())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_folders_inside_the_repo_can_be_copied() {
        assert!(check("node_modules\n# a comment\n\nsrc-tauri/target/\n./dist").is_ok());
        for bad in ["/etc", "../elsewhere", "a/../b", "."] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_folder_is_cloned_once_and_a_missing_one_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let (checkout, worktree) = (dir.path().join("app"), dir.path().join("wt"));
        std::fs::create_dir_all(checkout.join("node_modules/.bin")).unwrap();
        std::fs::write(checkout.join("node_modules/a.js"), "a").unwrap();
        std::os::unix::fs::symlink("../a.js", checkout.join("node_modules/.bin/a")).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();

        let copied = copy_all(&checkout, &worktree, "node_modules\nsrc-tauri/target");
        assert!(matches!(copied[0], (_, Copied::Cloned(_))), "{copied:?}");
        assert_eq!(copied[1].1, Copied::NotInCheckout);
        assert_eq!(
            std::fs::read_to_string(worktree.join("node_modules/a.js")).unwrap(),
            "a"
        );
        // Links inside come across as links, still pointing within the copy.
        assert_eq!(
            std::fs::read_link(worktree.join("node_modules/.bin/a")).unwrap(),
            Path::new("../a.js")
        );
        // A change in the copy leaves the checkout's alone.
        std::fs::write(worktree.join("node_modules/a.js"), "changed").unwrap();
        assert_eq!(
            std::fs::read_to_string(checkout.join("node_modules/a.js")).unwrap(),
            "a"
        );

        let again = copy_all(&checkout, &worktree, "node_modules");
        assert_eq!(again[0].1, Copied::AlreadyThere);
    }

    #[test]
    fn a_virtualenv_or_a_folder_of_checkouts_is_not_suggested() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".venv")).unwrap();
        std::fs::write(dir.path().join(".venv/pyvenv.cfg"), "").unwrap();
        std::fs::create_dir_all(dir.path().join("worktrees/feat-x")).unwrap();
        std::fs::write(dir.path().join("worktrees/feat-x/.git"), "gitdir: x").unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules")).unwrap();
        let ignored = vec![".venv".into(), "worktrees".into(), "node_modules".into()];
        let offered = suggestions(dir.path(), ignored);
        assert_eq!(offered, ["node_modules"]);
    }
}
