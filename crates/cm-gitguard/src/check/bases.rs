//! Where git runs a git folder's hooks, which a relative `core.hooksPath` starts from: the
//! top of the working tree in use, or the git folder itself when there is none. One git
//! folder may serve several working trees: the one its layout shows, the one `core.worktree`
//! names, and the folder holding any `.git` file or link that points at it (a submodule's
//! tree, or one made with `--separate-git-dir`). Every place seen while the folder is
//! guarded stays one, so taking a `.git` file or `core.worktree` away does not take a hooks
//! folder out of the guard while git can still put it back. Hooks for a push git receives
//! run in the git folder itself ([`from_git_folder`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::Env;
use super::config::MAX_CONFIG;
use crate::config::parse::parse;
use crate::config::value::expand_path;
use crate::fsops::{self, Contents};
use crate::paths;
use crate::repo::Layout;

/// Notes that the `.git` file or link at `pointer`, in the shared folder, sends git to
/// `gitdir`: git then runs its hooks at the top of the tree holding the pointer.
pub(super) fn pointed_at(env: &mut Env<'_>, gitdir: &Path, pointer: &Path) {
    let Some(tree) = pointer.parent() else {
        return;
    };
    let gitdir = paths::normalize(gitdir);
    let is_new = env
        .hook_bases
        .entry(gitdir.clone())
        .or_default()
        .insert(tree.to_owned());
    if is_new {
        // Checked already in this round without it: its hooks folders are checked again.
        env.pass.checked.remove(&gitdir);
    }
}

/// Every place `gitdir`'s hooks may run from. `config_files` are the configuration files
/// git reads for it.
pub(super) fn of(
    env: &mut Env<'_>,
    gitdir: &Path,
    layout: &Layout,
    config_files: &[PathBuf],
) -> BTreeSet<PathBuf> {
    let inside = config_files
        .iter()
        .filter(|file| paths::is_inside(file, env.folder));
    let mut found = configured_trees(gitdir, inside, env.home);
    // The tree above `.git`, a linked worktree, or else the git folder itself; never a
    // `.git` folder, where a relative value would make git's own files count as hooks.
    found.push(layout.hook_base.clone());
    let known = env.hook_bases.entry(paths::normalize(gitdir)).or_default();
    known.extend(found);
    known.clone()
}

/// The hooks folder `value`, a `core.hooksPath`, names for a push git receives into
/// `gitdir`: git runs those hooks in the git folder. The git folder itself and the folders
/// holding it do not count: git's own files, or the working tree's, would count as hooks.
pub(super) fn from_git_folder(gitdir: &Path, value: &[u8], home: &Path) -> Option<PathBuf> {
    let dir = paths::normalize(&expand_path(value, gitdir, home)?);
    paths::below(gitdir, &dir).is_none().then_some(dir)
}

/// The working trees `core.worktree` names in `files`: relative ones start at the git
/// folder, as git reads them.
fn configured_trees<'a>(
    gitdir: &Path,
    files: impl IntoIterator<Item = &'a PathBuf>,
    home: &Path,
) -> Vec<PathBuf> {
    let mut trees = Vec::new();
    for file in files {
        let Ok(Contents::File { bytes, .. }) = fsops::read(file, MAX_CONFIG) else {
            continue;
        };
        let Ok(entries) = parse(&bytes) else {
            continue;
        };
        for value in crate::config::values(&entries, b"core.worktree") {
            if let Some(tree) = expand_path(value, gitdir, home) {
                trees.push(paths::normalize(&tree));
            }
        }
    }
    trees
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn working_trees_named_by_the_configuration_start_at_the_git_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let gitdir = root.join("app/.git/modules/lib");
        std::fs::create_dir_all(&gitdir).unwrap();
        let config = gitdir.join("config");
        std::fs::write(
            &config,
            "[core]\n\tworktree = ../../../lib\n[core]\n\tworktree = /elsewhere/tree\n",
        )
        .unwrap();
        let included = root.join("app/extra.gitconfig");
        std::fs::write(&included, "[core]\n\tworktree = ../../../../other\n").unwrap();
        let broken = root.join("app/broken.gitconfig");
        std::fs::write(&broken, "[core\n\tworktree = nowhere\n").unwrap();
        let missing = root.join("app/missing.gitconfig");
        let files = [config, included, broken, missing];
        assert_eq!(
            configured_trees(&gitdir, &files, &root.join("home")),
            [
                root.join("app/lib"),
                PathBuf::from("/elsewhere/tree"),
                root.join("other"),
            ]
        );
    }

    #[test]
    fn hooks_for_a_received_push_start_at_the_git_folder() {
        let gitdir = Path::new("/w/app/.git");
        let home = Path::new("/home/u");
        let found = |value: &str| from_git_folder(gitdir, value.as_bytes(), home);
        assert_eq!(
            found(".githooks"),
            Some(PathBuf::from("/w/app/.git/.githooks"))
        );
        assert_eq!(
            found("../tools/hooks"),
            Some(PathBuf::from("/w/app/tools/hooks"))
        );
        assert_eq!(found("~/hooks"), Some(PathBuf::from("/home/u/hooks")));
        for holding in [".", "..", "./", "a/../..", "/w", "/"] {
            assert_eq!(found(holding), None, "{holding}");
        }
    }

    #[test]
    fn a_linked_configuration_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let gitdir = root.join("repo.git");
        std::fs::create_dir_all(&gitdir).unwrap();
        let real = root.join("real.gitconfig");
        std::fs::write(&real, "[core]\n\tworktree = ../tree\n").unwrap();
        let config = gitdir.join("config");
        std::os::unix::fs::symlink(&real, &config).unwrap();
        assert!(configured_trees(&gitdir, &[config], &root).is_empty());
    }
}
