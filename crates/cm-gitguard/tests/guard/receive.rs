//! Git runs the hooks of a push it receives in the git folder, so a relative
//! `core.hooksPath`, the repository's own or the global one, names a folder inside it then.
//! Each test first shows that git runs a hook planted there when nothing guards it.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_gitguard::ItemKind;

use crate::harness::{Harness, is_git_available};
use crate::planting::{commit, kinds, set_config, share, wait_for};

/// Plants a pre-receive hook in `dir` that leaves a marker when it runs. It is written
/// elsewhere and moved in whole.
fn plant_pre_receive(harness: &Harness, dir: &Path) -> PathBuf {
    let marker = harness.home.join("receive.ran");
    let script = harness.home.join("pre-receive");
    std::fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(dir).unwrap();
    std::fs::rename(&script, dir.join("pre-receive")).unwrap();
    marker
}

/// Pushes a new branch from `clone` and says whether the planted hook ran.
fn push_ran(harness: &Harness, clone: &Path, marker: &Path, branch: &str) -> bool {
    std::fs::write(clone.join(format!("{branch}.txt")), "hello\n").unwrap();
    harness.git(clone, &["add", "."]);
    harness.git(clone, &["commit", "-q", "-m", branch]);
    let refspec = format!("HEAD:refs/heads/{branch}");
    let output = harness.git(clone, &["push", "-q", "origin", &refspec]);
    assert!(output.status.success(), "{output:?}");
    marker.exists()
}

#[test]
fn hooks_for_a_push_received_into_a_shared_repository_are_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    assert!(commit(&harness, &app, "first.txt").status.success());
    set_config(&harness, &app, "core.hooksPath", ".githooks");
    let clone = harness.home.join("clone");
    let output = harness.git(
        &harness.home,
        &[
            "clone",
            "-q",
            app.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    let hooks = app.join(".git/.githooks");
    let marker = plant_pre_receive(&harness, &hooks);
    assert!(
        push_ran(&harness, &clone, &marker, "first"),
        "git runs the hook planted in {}",
        hooks.display()
    );
    std::fs::remove_file(&marker).unwrap();
    std::fs::remove_dir_all(&hooks).unwrap();

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_pre_receive(&harness, &hooks);
    wait_for(&harness, || !hooks.join("pre-receive").exists());

    assert!(
        !push_ran(&harness, &clone, &marker, "second"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn hooks_for_a_push_in_a_relative_global_hooks_folder_are_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    std::fs::write(
        harness.home.join(".gitconfig"),
        "[core]\n\thooksPath = .githooks\n",
    )
    .unwrap();
    let app = harness.repo("app");
    assert!(commit(&harness, &app, "first.txt").status.success());
    let clone = harness.home.join("clone");
    let output = harness.git(
        &harness.home,
        &[
            "clone",
            "-q",
            app.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    assert!(output.status.success(), "{output:?}");
    // The global value names a folder in the git folder for a push it receives.
    let hooks = app.join(".git/.githooks");
    let marker = plant_pre_receive(&harness, &hooks);
    assert!(
        push_ran(&harness, &clone, &marker, "first"),
        "git runs the hook planted in {}",
        hooks.display()
    );
    std::fs::remove_file(&marker).unwrap();
    std::fs::remove_dir_all(&hooks).unwrap();

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_pre_receive(&harness, &hooks);
    wait_for(&harness, || !hooks.join("pre-receive").exists());

    assert!(
        !push_ran(&harness, &clone, &marker, "second"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}
