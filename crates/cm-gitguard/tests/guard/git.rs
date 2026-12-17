//! The real git, to show that what the guard leaves behind no longer runs anything. Each
//! test first shows the planted program does run in an unguarded copy.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use crate::harness::{Harness, is_git_available};

/// A script that leaves a marker file when it runs.
fn marker_script(harness: &Harness, name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let marker = harness.home.join(format!("{name}.ran"));
    let script = harness.home.join(format!("{name}.sh"));
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    (script, marker)
}

fn commit_something(harness: &Harness, repo: &Path) {
    std::fs::write(repo.join("README"), "hello\n").unwrap();
    assert!(harness.git(repo, &["add", "README"]).status.success());
    let output = harness.git(repo, &["commit", "-q", "-m", "first"]);
    assert!(output.status.success(), "{output:?}");
}

fn plant_fsmonitor(repo: &Path, script: &Path) {
    let config = repo.join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!("[core]\n\tfsmonitor = {}\n", script.display()));
    std::fs::write(&config, text).unwrap();
}

#[test]
fn git_status_no_longer_runs_a_planted_fsmonitor() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (script, marker) = marker_script(&harness, "fsmonitor");

    let control = harness.home.join("control");
    std::fs::create_dir_all(&control).unwrap();
    assert!(
        harness
            .git(&control, &["init", "-q", "-b", "main"])
            .status
            .success()
    );
    commit_something(&harness, &control);
    plant_fsmonitor(&control, &script);
    harness.git(&control, &["status"]);
    assert!(
        marker.exists(),
        "the planted fsmonitor runs where nothing guards it"
    );
    std::fs::remove_file(&marker).unwrap();

    let repo = harness.repo("app");
    commit_something(&harness, &repo);
    harness.writers(&[]);
    harness.writers(&["claude1"]);
    plant_fsmonitor(&repo, &script);
    harness.settle();

    let output = harness.git(&repo, &["status"]);
    assert!(output.status.success(), "{output:?}");
    assert!(!marker.exists(), "git ran the planted fsmonitor");
}

#[test]
fn git_commit_no_longer_runs_a_planted_hook() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (script, marker) = marker_script(&harness, "hook");
    let plant = |repo: &Path| {
        // Copied elsewhere and moved in whole: the guard may take it out at once.
        let copy = harness.home.join("pre-commit");
        std::fs::copy(&script, &copy).unwrap();
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&copy, repo.join(".git/hooks/pre-commit")).unwrap();
    };

    let control = harness.home.join("control");
    std::fs::create_dir_all(&control).unwrap();
    assert!(
        harness
            .git(&control, &["init", "-q", "-b", "main"])
            .status
            .success()
    );
    plant(&control);
    commit_something(&harness, &control);
    assert!(
        marker.exists(),
        "the planted hook runs where nothing guards it"
    );
    std::fs::remove_file(&marker).unwrap();

    let repo = harness.repo("app");
    harness.writers(&[]);
    harness.writers(&["claude1"]);
    plant(&repo);
    harness.settle();

    commit_something(&harness, &repo);
    assert!(!marker.exists(), "git ran the planted hook");
}
