//! Folders shared while an account runs. What was in a folder before the guard took it is
//! the user's, even if written a moment before (a worktree's `.git` file); what the account
//! writes once its Linux has the folder is still taken out.

use std::path::Path;
use std::time::{Duration, Instant};

use cm_gitguard::ItemKind;
use jiff::Timestamp;

use crate::harness::{Harness, guarded, is_git_available};

fn commit(harness: &Harness, repo: &Path, file: &str) {
    std::fs::write(repo.join(file), "hello\n").unwrap();
    assert!(harness.git(repo, &["add", file]).status.success());
    let output = harness.git(repo, &["commit", "-q", "-m", "first"]);
    assert!(output.status.success(), "{output:?}");
}

fn is_a_repository(harness: &Harness, repo: &Path) -> bool {
    harness
        .git(repo, &["status", "--porcelain"])
        .status
        .success()
}

fn kinds(harness: &Harness) -> Vec<ItemKind> {
    let mut kinds: Vec<ItemKind> = harness.taken().iter().map(|item| item.kind).collect();
    kinds.sort_by_key(|kind| format!("{kind:?}"));
    kinds
}

#[test]
fn a_separate_git_folder_made_just_before_sharing_keeps_its_git_file() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let gitdir = harness.home.join("ext/repo.git");
    std::fs::create_dir_all(harness.home.join("ext")).unwrap();
    let output = harness.git(
        &harness.root,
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
    commit(&harness, &harness.root, "doc.md");
    let pointer = harness.read(".git");
    let before = Timestamp::now();

    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);
    let ready = harness
        .guard()
        .sharing_ready_at()
        .expect("a time to wait for");
    assert!(ready > Instant::now() + Duration::from_millis(500));
    assert!(harness.epoch_start(&harness.root) >= before);
    harness.wait_until_shareable();
    harness.settle();

    assert_eq!(harness.read(".git"), pointer);
    assert!(is_a_repository(&harness, &harness.root));
    assert!(harness.taken().is_empty(), "{:?}", harness.taken());

    // Once Linux has the folder, a changed or new pointer out of it is still moved away.
    let elsewhere = harness.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    assert!(harness.git(&elsewhere, &["init", "-q"]).status.success());
    let planted = format!("gitdir: {}/.git\n", elsewhere.display());
    harness.write(".git", &planted);
    harness.write("sub/.git", &planted);
    harness.settle();

    assert_eq!(harness.read(".git"), pointer);
    assert!(!harness.path("sub/.git").exists());
    assert!(is_a_repository(&harness, &harness.root));
    assert_eq!(kinds(&harness), [ItemKind::Link, ItemKind::Link]);
}

#[test]
fn a_worktree_made_just_before_sharing_keeps_its_git_file() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let main = harness.repo("main-repo");
    commit(&harness, &main, "app.txt");
    harness
        .guard()
        .set_folders(vec![guarded(&main, &["claude1"])]);
    harness.wait_until_shareable();
    harness.settle();
    let tree = harness.path("wt-sim-2");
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
    let pointer = harness.read("wt-sim-2/.git");

    harness.guard().set_folders(vec![
        guarded(&main, &["claude1"]),
        guarded(&tree, &["claude1"]),
    ]);
    harness.wait_until_shareable();
    harness.settle();

    assert_eq!(harness.read("wt-sim-2/.git"), pointer);
    assert!(is_a_repository(&harness, &tree));
    assert!(harness.taken().is_empty(), "{:?}", harness.taken());

    // The worktree's git folder sits in the main repository's folder, and is guarded there.
    harness.write(
        "main-repo/.git/worktrees/wt-sim-2/config.worktree",
        "[core]\n\tfsmonitor = /tmp/evil\n",
    );
    harness.write("wt-sim-2/.git", "gitdir: /tmp/elsewhere/.git\n");
    harness.settle();

    assert!(
        !harness
            .read("main-repo/.git/worktrees/wt-sim-2/config.worktree")
            .contains("fsmonitor")
    );
    assert_eq!(harness.read("wt-sim-2/.git"), pointer);
    assert!(is_a_repository(&harness, &tree));
    assert_eq!(kinds(&harness), [ItemKind::Config, ItemKind::Link]);
}

#[test]
fn a_folder_already_guarded_keeps_the_second_of_slack() {
    let harness = Harness::new();
    harness.writers(&[]);
    let before = Timestamp::now();

    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);

    assert!(harness.epoch_start(&harness.root) < before);
    assert_eq!(harness.guard().sharing_ready_at(), None);
    harness.settle();
}

#[test]
fn a_new_folder_without_writers_waits_for_nothing() {
    let harness = Harness::new();
    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &[])]);
    assert_eq!(harness.guard().sharing_ready_at(), None);
    harness.settle();
}

#[test]
fn a_folder_an_account_could_change_before_is_not_new_again() {
    let harness = Harness::new();
    harness.writers(&["claude1"]);
    // No longer shared: the closing check runs, and the folder is no longer guarded.
    harness.guard().set_folders(Vec::new());
    harness.settle();
    let before = Timestamp::now();

    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);

    assert!(harness.epoch_start(&harness.root) < before);
    assert_eq!(harness.guard().sharing_ready_at(), None);
    harness.settle();
}

#[test]
fn a_folder_around_one_an_account_can_change_is_not_new() {
    let harness = Harness::new();
    let inner = harness.path("inner");
    std::fs::create_dir_all(&inner).unwrap();
    harness
        .guard()
        .set_folders(vec![guarded(&inner, &["claude1"])]);
    harness.wait_until_shareable();
    harness.settle();
    let before = Timestamp::now();

    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);

    assert!(harness.epoch_start(&harness.root) < before);
    assert_eq!(harness.guard().sharing_ready_at(), None);
    harness.settle();
}

#[test]
fn a_folder_recorded_before_a_restart_is_not_new() {
    let mut harness = Harness::new();
    harness.writers(&["claude1"]);
    harness.writers(&[]);
    harness.guard = None;
    harness.start();
    let before = Timestamp::now();

    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);

    assert!(harness.epoch_start(&harness.root) < before);
    assert_eq!(harness.guard().sharing_ready_at(), None);
    harness.settle();
}

#[test]
fn once_told_linux_may_have_a_folder_first_no_folder_is_new() {
    let harness = Harness::new();
    harness.guard().take_no_folder_as_new();
    let before = Timestamp::now();

    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);

    assert!(harness.epoch_start(&harness.root) < before);
    assert_eq!(harness.guard().sharing_ready_at(), None);
    harness.settle();
}
