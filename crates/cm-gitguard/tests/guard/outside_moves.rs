//! What leads a worktree's `.git` file to the configuration git reads may change without
//! any file read before changing: the worktree's git folder in another shared folder can turn
//! into a file and back, or become a link that later leads elsewhere, also while the guard is
//! not running. The guard reads again and guards what git then reads.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_gitguard::ItemKind;

use crate::harness::{Harness, is_git_available};
use crate::planting::{
    commit, hook_ran, hook_runs_unguarded, kinds, plant_hook, set_config, share, wait_for,
};

/// The main repository is one shared folder and its worktree another; inside the main
/// repository's folder sits another repository of the user's whose configuration names a
/// relative hooks folder.
fn worktree_layout(harness: &Harness, main_hooks: Option<&str>) -> (PathBuf, PathBuf) {
    let main = harness.repo("main-repo");
    assert!(commit(harness, &main, "app.txt").status.success());
    let tree = harness.path("feature");
    let output = harness.git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feat",
            tree.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let lib = harness.repo("main-repo/vendor/lib");
    set_config(harness, &lib, "core.hooksPath", ".lib-hooks");
    if let Some(hooks) = main_hooks {
        set_config(harness, &main, "core.hooksPath", hooks);
    }
    (main, tree)
}

/// Gives the once-a-second look at configuration outside the folder time to run.
fn pause(harness: &Harness) {
    std::thread::sleep(Duration::from_millis(2500));
    harness.settle();
}

/// Plants a hook in `dir`, waits for the guard to take it out, and checks that git does not
/// run it in `tree`.
fn planted_hook_is_taken_out(harness: &Harness, tree: &Path, dir: &Path) {
    let marker = plant_hook(harness, dir);
    wait_for(harness, || !dir.join("pre-commit").exists());

    assert!(
        !hook_ran(harness, tree, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(harness), [ItemKind::Hook]);
}

#[test]
fn a_worktree_git_folder_that_turns_into_a_file_and_back_is_read_again() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (main, tree) = worktree_layout(&harness, None);
    share(&harness, &[main.as_path(), tree.as_path()]);

    let worktrees = main.join(".git/worktrees");
    std::fs::rename(worktrees.join("feature"), worktrees.join("feature.bak")).unwrap();
    std::fs::write(worktrees.join("feature"), "not a folder\n").unwrap();
    pause(&harness);
    std::fs::remove_file(worktrees.join("feature")).unwrap();
    std::fs::write(
        worktrees.join("feature.bak/commondir"),
        "../../../vendor/lib/.git\n",
    )
    .unwrap();
    std::fs::rename(worktrees.join("feature.bak"), worktrees.join("feature")).unwrap();
    pause(&harness);

    planted_hook_is_taken_out(&harness, &tree, &tree.join(".lib-hooks"));
}

#[test]
fn a_link_on_the_way_to_a_worktree_git_folder_is_followed_again_when_it_changes() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (main, tree) = worktree_layout(&harness, None);
    share(&harness, &[main.as_path(), tree.as_path()]);

    // The worktree's git folder moves behind a link, which later leads to the other
    // repository's git folder.
    let worktrees = main.join(".git/worktrees");
    std::fs::rename(worktrees.join("feature"), worktrees.join("feature.real")).unwrap();
    std::os::unix::fs::symlink("feature.real", worktrees.join("feature")).unwrap();
    pause(&harness);
    std::os::unix::fs::symlink("../../vendor/lib/.git", worktrees.join("feature.tmp")).unwrap();
    std::fs::rename(worktrees.join("feature.tmp"), worktrees.join("feature")).unwrap();
    pause(&harness);

    planted_hook_is_taken_out(&harness, &tree, &tree.join(".lib-hooks"));
}

#[test]
fn a_link_on_the_way_may_lead_to_a_repository_in_no_shared_folder() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (main, tree) = worktree_layout(&harness, None);
    // Another repository of the user's, in no shared folder, set up the way husky does it.
    let other = harness.home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    assert!(
        harness
            .git(&other, &["init", "-q", "-b", "main"])
            .status
            .success()
    );
    set_config(&harness, &other, "core.hooksPath", ".husky/_");
    share(&harness, &[main.as_path(), tree.as_path()]);

    let worktrees = main.join(".git/worktrees");
    std::fs::rename(worktrees.join("feature"), worktrees.join("feature.real")).unwrap();
    std::os::unix::fs::symlink("feature.real", worktrees.join("feature")).unwrap();
    pause(&harness);
    std::os::unix::fs::symlink(other.join(".git"), worktrees.join("feature.tmp")).unwrap();
    std::fs::rename(worktrees.join("feature.tmp"), worktrees.join("feature")).unwrap();
    pause(&harness);

    planted_hook_is_taken_out(&harness, &tree, &tree.join(".husky/_"));
}

#[test]
fn a_worktree_git_folder_that_is_a_file_when_the_guard_starts_is_read_once_it_is_a_folder() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let (main, tree) = worktree_layout(&harness, Some(".githooks"));
    hook_runs_unguarded(&harness, &tree, &tree.join(".githooks"));
    share(&harness, &[main.as_path(), tree.as_path()]);

    let worktrees = main.join(".git/worktrees");
    std::fs::rename(worktrees.join("feature"), worktrees.join("feature.bak")).unwrap();
    std::fs::write(worktrees.join("feature"), "not a folder\n").unwrap();
    pause(&harness);
    // The background service starts again.
    harness.guard = None;
    harness.start();
    share(&harness, &[main.as_path(), tree.as_path()]);
    std::fs::remove_file(worktrees.join("feature")).unwrap();
    std::fs::rename(worktrees.join("feature.bak"), worktrees.join("feature")).unwrap();
    pause(&harness);

    planted_hook_is_taken_out(&harness, &tree, &tree.join(".githooks"));
}
