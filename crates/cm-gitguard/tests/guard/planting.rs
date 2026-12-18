//! Planting hooks the way an account in Linux would, and checking with the real git
//! whether they run on the Mac.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::time::{Duration, Instant};

use cm_gitguard::ItemKind;

use crate::harness::{Harness, guarded};

/// Plants a pre-commit hook in `dir` that leaves a marker when it runs. It is written
/// elsewhere and moved in whole: the guard may take it out at once.
pub fn plant_hook(harness: &Harness, dir: &Path) -> PathBuf {
    let marker = harness.home.join("hook.ran");
    let script = harness.home.join("pre-commit");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::rename(&script, dir.join("pre-commit")).unwrap();
    marker
}

/// Shows that git runs a hook planted in `dir` while nothing guards it, then clears it away.
pub fn hook_runs_unguarded(harness: &Harness, repo: &Path, dir: &Path) {
    let marker = plant_hook(harness, dir);
    let output = commit(harness, repo, "unguarded.txt");
    assert!(output.status.success(), "{output:?}");
    assert!(
        marker.exists(),
        "git runs the hook planted in {}",
        dir.display()
    );
    std::fs::remove_file(&marker).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

pub fn commit(harness: &Harness, repo: &Path, file: &str) -> Output {
    std::fs::write(repo.join(file), "hello\n").unwrap();
    harness.git(repo, &["add", file]);
    harness.git(repo, &["commit", "-q", "-m", file])
}

pub fn set_config(harness: &Harness, repo: &Path, key: &str, value: &str) {
    let output = harness.git(repo, &["config", key, value]);
    assert!(output.status.success(), "{output:?}");
}

/// Guards these folders, first with no account running (what is there is the user's), then
/// with one, and waits as the background service does before Linux has them.
pub fn share(harness: &Harness, folders: &[&Path]) {
    for writers in [&[][..], &["claude1"][..]] {
        let list = folders
            .iter()
            .map(|folder| guarded(folder, writers))
            .collect();
        harness.guard().set_folders(list);
        harness.wait_until_shareable();
        harness.settle();
    }
}

/// Waits up to a few seconds for something the guard notices on its own (configuration
/// outside shared folders is looked at again about once a second), then for it to settle.
pub fn wait_for(harness: &Harness, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    harness.settle();
}

/// Commits in `repo` and says whether the planted hook ran.
pub fn hook_ran(harness: &Harness, repo: &Path, marker: &Path, file: &str) -> bool {
    commit(harness, repo, file);
    marker.exists()
}

pub fn kinds(harness: &Harness) -> Vec<ItemKind> {
    let mut kinds: Vec<ItemKind> = harness.taken().iter().map(|item| item.kind).collect();
    kinds.sort_by_key(|kind| format!("{kind:?}"));
    kinds
}
