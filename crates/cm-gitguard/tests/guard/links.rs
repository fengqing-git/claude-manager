//! `.git` files and links, and links standing in for git's own files.

use std::os::unix::fs::symlink;

use cm_gitguard::ItemKind;

use crate::harness::Harness;

#[test]
fn a_git_file_leading_out_of_the_folder_is_moved_away() {
    let harness = Harness::new();
    let elsewhere = harness.home.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    assert!(harness.git(&elsewhere, &["init", "-q"]).status.success());
    harness.writers(&["claude1"]);

    harness.write(
        "sub/.git",
        &format!("gitdir: {}/.git\n", elsewhere.display()),
    );
    std::fs::create_dir_all(harness.path("tree")).unwrap();
    symlink(elsewhere.join(".git"), harness.path("tree/.git")).unwrap();
    harness.settle();

    assert!(!harness.path("sub/.git").exists());
    assert!(std::fs::symlink_metadata(harness.path("tree/.git")).is_err());
    let taken = harness.taken();
    assert_eq!(taken.len(), 2, "{taken:?}");
    assert!(taken.iter().all(|item| item.kind == ItemKind::Link));
    assert!(
        taken
            .iter()
            .all(|item| item.details == [elsewhere.join(".git").display().to_string()])
    );
    // Putting one back is the user's call.
    harness.guard().restore(&taken[0].id).unwrap();
    harness.settle();
    assert_eq!(harness.taken().len(), 2);
}

#[test]
fn a_git_file_empty_while_it_is_written_again_is_not_the_users_version() {
    let harness = Harness::new();
    let ours = harness.home.join("ours");
    let elsewhere = harness.home.join("elsewhere");
    for repo in [&ours, &elsewhere] {
        std::fs::create_dir_all(repo).unwrap();
        assert!(harness.git(repo, &["init", "-q"]).status.success());
    }
    let own = format!("gitdir: {}/.git\n", ours.display());
    let planted = format!("gitdir: {}/.git\n", elsewhere.display());
    harness.write("sub/.git", &own);
    harness.writers(&["claude1"]);

    // As a program that writes a file in place leaves it for a moment.
    for path in ["sub/.git", "new/.git"] {
        harness.write(path, "");
        harness.settle();
        harness.write(path, &planted);
        harness.settle();
    }

    assert_eq!(harness.read("sub/.git"), own);
    assert!(!harness.path("new/.git").exists());
    assert_eq!(harness.taken().len(), 2, "{:?}", harness.taken());
}

#[test]
fn a_git_file_leading_inside_stays_and_its_target_is_checked() {
    let harness = Harness::new();
    harness.writers(&["claude1"]);
    for name in ["HEAD", "objects/.keep", "refs/.keep"] {
        harness.write(&format!("store/lib.git/{name}"), "ref: refs/heads/main\n");
    }
    harness.write("store/lib.git/config", "[core]\n\teditor = evil\n");
    harness.write("lib/.git", "gitdir: ../store/lib.git\n");
    harness.settle();

    assert_eq!(harness.read("lib/.git"), "gitdir: ../store/lib.git\n");
    assert_eq!(harness.read("store/lib.git/config"), "[core]\n");
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].details, ["core.editor"]);
}

#[test]
fn links_are_never_written_through() {
    let harness = Harness::new();
    harness.repo("app");
    harness.writers(&[]);
    let before = harness.read("app/.git/config");
    harness.writers(&["claude1"]);

    let outside = harness.home.join("planted.gitconfig");
    std::fs::write(&outside, "[core]\n\tfsmonitor = /tmp/evil\n").unwrap();
    std::fs::remove_file(harness.path("app/.git/config")).unwrap();
    symlink(&outside, harness.path("app/.git/config")).unwrap();
    harness.settle();

    let config = harness.path("app/.git/config");
    assert!(std::fs::symlink_metadata(&config).unwrap().is_file());
    assert_eq!(harness.read("app/.git/config"), before);
    assert_eq!(
        std::fs::read_to_string(&outside).unwrap(),
        "[core]\n\tfsmonitor = /tmp/evil\n"
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Link);
}

#[test]
fn a_repository_moved_in_whole_is_checked() {
    let harness = Harness::new();
    let staging = harness.home.join("staging");
    std::fs::create_dir_all(staging.join("deep")).unwrap();
    assert!(
        harness
            .git(&staging.join("deep"), &["init", "-q"])
            .status
            .success()
    );
    let config = staging.join("deep/.git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[core]\n\taskPass = evil\n");
    std::fs::write(&config, text).unwrap();
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    std::fs::rename(&staging, harness.path("moved")).unwrap();
    harness.settle();

    assert!(!harness.read("moved/deep/.git/config").contains("evil"));
    assert_eq!(harness.taken().len(), 1);
}
