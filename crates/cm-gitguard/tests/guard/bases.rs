//! Hooks folders a relative `core.hooksPath` names for a git folder not called `.git`: git
//! runs hooks at the top of the working tree in use, which a submodule's `core.worktree` and
//! the `.git` file in that tree name, not in the git folder. Each test first shows that git
//! runs a hook planted there when nothing guards it.

use std::path::{Path, PathBuf};

use cm_gitguard::ItemKind;

use crate::harness::{Harness, is_git_available};
use crate::planting::{
    commit, hook_ran, hook_runs_unguarded, kinds, plant_hook, set_config, share,
};

/// Adds a submodule at `name` in `app`, cloned from a repository in the home folder. Git
/// keeps its git folder in `app/.git/modules/<name>`, names the tree in its `core.worktree`,
/// and leaves a `.git` file in the tree.
fn add_submodule(harness: &Harness, app: &Path, name: &str) -> PathBuf {
    let source = harness.home.join(format!("{name}-source"));
    std::fs::create_dir_all(&source).unwrap();
    assert!(
        harness
            .git(&source, &["init", "-q", "-b", "main"])
            .status
            .success()
    );
    assert!(commit(harness, &source, "lib.txt").status.success());
    let output = harness.git(
        app,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            source.to_str().unwrap(),
            name,
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let gitdir = app.join(".git/modules").join(name);
    assert!(gitdir.join("HEAD").exists());
    let config = std::fs::read_to_string(gitdir.join("config")).unwrap();
    assert!(config.contains("worktree"), "{config}");
    app.join(name)
}

/// A repository at `relative` whose git folder is `gitdir`, both in the shared folder, as
/// `git init --separate-git-dir` makes it: only the `.git` file names the tree.
fn separate_repo_inside(harness: &Harness, relative: &str, gitdir: &str) -> PathBuf {
    let tree = harness.path(relative);
    let gitdir = harness.path(gitdir);
    std::fs::create_dir_all(&tree).unwrap();
    std::fs::create_dir_all(gitdir.parent().unwrap()).unwrap();
    let output = harness.git(
        &tree,
        &[
            "init",
            "-q",
            "-b",
            "main",
            "--separate-git-dir",
            gitdir.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let config = std::fs::read_to_string(gitdir.join("config")).unwrap();
    assert!(!config.contains("worktree"), "{config}");
    tree
}

#[test]
fn hooks_named_by_a_submodule_are_guarded_in_its_working_tree() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    let lib = add_submodule(&harness, &app, "lib");
    set_config(&harness, &lib, "core.hooksPath", ".githooks");
    hook_runs_unguarded(&harness, &lib, &lib.join(".githooks"));

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &lib.join(".githooks"));
    harness.settle();

    assert!(
        !hook_ran(&harness, &lib, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(!lib.join(".githooks/pre-commit").exists());
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].path, lib.join(".githooks"));
}

#[test]
fn hooks_named_by_a_git_folder_kept_apart_in_the_same_shared_folder_are_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo_inside(&harness, "app", "meta/app.git");
    set_config(&harness, &app, "core.hooksPath", ".githooks");
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    harness.settle();

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(!app.join(".githooks/pre-commit").exists());
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].path, app.join(".githooks"));
}

#[test]
fn a_submodule_tree_stays_guarded_while_its_git_file_and_core_worktree_are_gone() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    let lib = add_submodule(&harness, &app, "lib");
    set_config(&harness, &lib, "core.hooksPath", ".githooks");
    hook_runs_unguarded(&harness, &lib, &lib.join(".githooks"));
    let pointer = harness.read("app/lib/.git");
    let config = app.join(".git/modules/lib/config");

    share(&harness, &[harness.root.as_path()]);
    // Both ways the tree is known are taken away, and a hook is planted in it.
    std::fs::remove_file(lib.join(".git")).unwrap();
    let output = harness.git(
        &app,
        &[
            "config",
            "--file",
            config.to_str().unwrap(),
            "--unset",
            "core.worktree",
        ],
    );
    assert!(output.status.success(), "{output:?}");
    harness.settle();
    let marker = plant_hook(&harness, &lib.join(".githooks"));
    harness.settle();
    let is_taken_first = !lib.join(".githooks/pre-commit").exists();
    // Git puts the `.git` file back (as `git submodule update` does) and runs hooks at once.
    harness.write("app/lib/.git", &pointer);

    assert!(
        !hook_ran(&harness, &lib, &marker, "after.txt"),
        "git ran the planted hook"
    );
    // Taken out while nothing named the tree, not only once the `.git` file is back.
    assert!(
        is_taken_first,
        "the planted hook stayed until git put the `.git` file back"
    );
    assert!(!lib.join(".githooks/pre-commit").exists());
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}
