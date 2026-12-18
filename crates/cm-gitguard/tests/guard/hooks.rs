//! Hooks written while an account can change the folder.

use std::os::unix::fs::PermissionsExt;

use cm_gitguard::{ItemKind, RestoreError};

use crate::harness::Harness;

fn make_executable(path: &std::path::Path) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn is_executable(path: &std::path::Path) -> bool {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o111 != 0
}

#[test]
fn new_hooks_are_moved_away_and_can_be_put_back() {
    let harness = Harness::new();
    harness.repo("app");
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    let hook = harness.path("app/.git/hooks/pre-commit");
    // Written elsewhere and moved in whole: the guard may take it out at once.
    let script = harness.home.join("pre-commit");
    std::fs::write(&script, "#!/bin/sh\necho planted\n").unwrap();
    make_executable(&script);
    std::fs::rename(&script, &hook).unwrap();
    harness.write("app/.git/hooks/post-merge.sample", "#!/bin/sh\n");
    harness.settle();

    assert!(!hook.exists());
    assert!(harness.path("app/.git/hooks/post-merge.sample").exists());
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].details, ["pre-commit"]);
    assert_eq!(taken[0].path, harness.path("app/.git/hooks"));

    harness.guard().restore(&taken[0].id).unwrap();
    harness.settle();
    assert_eq!(
        harness.read("app/.git/hooks/pre-commit"),
        "#!/bin/sh\necho planted\n"
    );
    assert!(is_executable(&hook));
    assert_eq!(harness.taken().len(), 1, "a restored hook stays");
}

#[test]
fn a_changed_hook_goes_back_to_the_users_version() {
    let harness = Harness::new();
    harness.repo("app");
    harness.write("app/.githooks/pre-push", "#!/bin/sh\necho mine\n");
    make_executable(&harness.path("app/.githooks/pre-push"));
    harness.append("app/.git/config", "[core]\n\thooksPath = .githooks\n");
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    harness.write("app/.githooks/pre-push", "#!/bin/sh\necho planted\n");
    harness.settle();

    assert_eq!(
        harness.read("app/.githooks/pre-push"),
        "#!/bin/sh\necho mine\n"
    );
    assert!(is_executable(&harness.path("app/.githooks/pre-push")));
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].details, ["pre-push"]);
    assert_eq!(taken[0].path, harness.path("app/.githooks"));

    // Changed again since: putting the planted version back would replace the user's.
    harness.writers(&[]);
    harness.write("app/.githooks/pre-push", "#!/bin/sh\necho mine again\n");
    harness.settle();
    assert!(matches!(
        harness.guard().restore(&taken[0].id),
        Err(RestoreError::Changed { .. })
    ));
}

#[test]
fn hooks_in_a_bare_repository_and_a_submodule_are_guarded() {
    let harness = Harness::new();
    let bare = harness.path("srv/x.git");
    std::fs::create_dir_all(&bare).unwrap();
    assert!(
        harness
            .git(&bare, &["init", "-q", "--bare"])
            .status
            .success()
    );
    harness.repo("app");
    for name in ["HEAD", "objects/.keep", "refs/.keep"] {
        harness.write(
            &format!("app/.git/modules/lib/{name}"),
            "ref: refs/heads/main\n",
        );
    }
    harness.write(
        "app/.git/modules/lib/config",
        "[core]\n\tworktree = ../../../lib\n",
    );
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    harness.write("srv/x.git/hooks/post-receive", "#!/bin/sh\n");
    harness.write("app/.git/modules/lib/hooks/post-checkout", "#!/bin/sh\n");
    harness.append("app/.git/modules/lib/config", "[core]\n\tpager = evil\n");
    harness.settle();

    assert!(!harness.path("srv/x.git/hooks/post-receive").exists());
    assert!(
        !harness
            .path("app/.git/modules/lib/hooks/post-checkout")
            .exists()
    );
    let config = harness.read("app/.git/modules/lib/config");
    assert!(
        config.contains("worktree = ../../../lib") && !config.contains("evil"),
        "{config}"
    );
    assert_eq!(harness.taken().len(), 3);
}

#[test]
fn a_global_hooks_folder_inside_the_shared_folder_is_guarded() {
    let harness = Harness::new();
    let hooks = harness.path("dotfiles/git-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(
        harness.home.join(".gitconfig"),
        format!("[core]\n\thooksPath = {}\n", hooks.display()),
    )
    .unwrap();
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    harness.write(
        "dotfiles/git-hooks/post-checkout",
        "#!/bin/sh\necho planted\n",
    );
    harness.settle();

    assert!(!hooks.join("post-checkout").exists());
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].repo, harness.home.join(".gitconfig"));
}
