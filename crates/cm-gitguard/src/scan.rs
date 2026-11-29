//! Finding repositories in a folder: every `.git` entry and every git folder by another
//! name (bare repositories), without following links and without reading git's object store.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::fsops::{self, Kind};
use crate::paths::same_name;
use crate::repo;

/// A walk stops after this many folders, so no tree keeps the guard busy for ever.
const MAX_FOLDERS: usize = 4_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Found {
    /// A `.git` folder, file, or link.
    DotGit(PathBuf),
    /// A git folder not named `.git`.
    GitDir(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Complete,
    Stopped,
    TooLarge,
}

fn has(entries: &[(std::ffi::OsString, Kind)], name: &str) -> bool {
    entries
        .iter()
        .any(|(entry, _)| same_name(entry, OsStr::new(name)))
}

/// Walks `start` and reports what it finds. Inside a git folder only `modules` and
/// `worktrees` are searched, for the git folders of submodules and linked worktrees.
pub(crate) fn walk(start: &Path, stop: &AtomicBool, found: &mut dyn FnMut(Found)) -> Outcome {
    let mut stack = vec![start.to_owned()];
    let mut visited = 0;
    while let Some(dir) = stack.pop() {
        if stop.load(Ordering::Relaxed) {
            return Outcome::Stopped;
        }
        visited += 1;
        if visited > MAX_FOLDERS {
            tracing::warn!(folder = %start.display(), "a shared folder is too large to check completely");
            return Outcome::TooLarge;
        }
        let Ok(Some(entries)) = fsops::list(&dir) else {
            continue;
        };
        let is_gitdir = has(&entries, "HEAD")
            && (has(&entries, "commondir") || (has(&entries, "objects") && has(&entries, "refs")))
            && repo::is_gitdir(&dir);
        if is_gitdir {
            found(Found::GitDir(dir.clone()));
        }
        for (name, kind) in entries {
            if same_name(&name, OsStr::new(".git")) {
                found(Found::DotGit(dir.join(".git")));
                continue;
            }
            let is_searched = !is_gitdir
                || same_name(&name, OsStr::new("modules"))
                || same_name(&name, OsStr::new("worktrees"));
            if kind == Kind::Directory && is_searched {
                stack.push(dir.join(name));
            }
        }
    }
    Outcome::Complete
}

/// Git folders of submodules and linked worktrees kept inside `gitdir`.
pub(crate) fn nested_gitdirs(gitdir: &Path) -> Vec<PathBuf> {
    let stop = AtomicBool::new(false);
    let mut nested = Vec::new();
    for name in ["modules", "worktrees"] {
        walk(&gitdir.join(name), &stop, &mut |found| {
            if let Found::GitDir(dir) = found {
                nested.push(dir);
            }
        });
    }
    nested
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    #[cfg(unix)]
    use std::os::unix::fs::symlink;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir as symlink;

    use super::*;

    fn git_folder(path: &Path) {
        std::fs::create_dir_all(path.join("objects")).unwrap();
        std::fs::create_dir_all(path.join("refs")).unwrap();
        std::fs::write(path.join("HEAD"), b"ref: refs/heads/main\n").unwrap();
    }

    #[test]
    fn finds_repositories_without_following_links() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        git_folder(&root.join("app/.git"));
        git_folder(&root.join("app/.git/modules/lib"));
        git_folder(&root.join("deep/a/b/bare.git"));
        std::fs::create_dir_all(root.join("app/sub")).unwrap();
        std::fs::write(root.join("app/sub/.git"), b"gitdir: ../.git/modules/lib\n").unwrap();
        let outside = tempfile::tempdir().unwrap();
        git_folder(&outside.path().join("hidden.git"));
        symlink(outside.path(), root.join("link")).unwrap();

        let mut found = Vec::new();
        let outcome = walk(&root, &AtomicBool::new(false), &mut |item| found.push(item));
        assert_eq!(outcome, Outcome::Complete);
        found.sort_by_key(|item| format!("{item:?}"));
        assert_eq!(
            found,
            [
                Found::DotGit(root.join("app/.git")),
                Found::DotGit(root.join("app/sub/.git")),
                Found::GitDir(root.join("deep/a/b/bare.git")),
            ]
        );
        assert_eq!(
            nested_gitdirs(&root.join("app/.git")),
            [root.join("app/.git/modules/lib")]
        );
    }
}
