//! A link standing where a folder above a hooks folder or an included file belongs sends git
//! to whatever it leads to. A new one is taken out like a link in their place.

use std::path::{Path, PathBuf};

use cm_gitguard::ItemKind;

use crate::harness::{Harness, is_git_available};
use crate::planting::{
    commit, hook_ran, hook_runs_unguarded, plant_hook, set_config, share, wait_for,
};

/// Puts a link to the folder `elsewhere` in the place of `folder`, which moves aside.
fn link_in_place_of(folder: &Path, elsewhere: &str) {
    let mut aside = folder.as_os_str().to_owned();
    aside.push(".old");
    std::fs::rename(folder, aside).unwrap();
    std::os::unix::fs::symlink(elsewhere, folder).unwrap();
}

/// Waits for the link at `path` to be taken out, then checks that git in `repo` does not run
/// the hook planted elsewhere and that only the link was taken.
fn link_is_taken_out(harness: &Harness, repo: &Path, path: &Path, marker: &Path) {
    wait_for(harness, || std::fs::symlink_metadata(path).is_err());

    assert!(
        !hook_ran(harness, repo, marker, "after.txt"),
        "git ran the planted hook"
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Link);
    assert_eq!(taken[0].path, path);
}

#[test]
fn a_link_above_a_hooks_folder_is_taken_out() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    set_config(&harness, &app, "core.hooksPath", "tools/hooks");
    hook_runs_unguarded(&harness, &app, &app.join("tools/hooks"));
    std::fs::create_dir_all(app.join("tools/hooks")).unwrap();
    share(&harness, &[harness.root.as_path()]);

    let marker = plant_hook(&harness, &app.join("elsewhere/hooks"));
    link_in_place_of(&app.join("tools"), "elsewhere");

    link_is_taken_out(&harness, &app, &app.join("tools"), &marker);
}

#[test]
fn a_link_above_a_hooks_folder_named_from_outside_is_taken_out() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.path("app");
    std::fs::create_dir_all(&app).unwrap();
    let gitdir: PathBuf = harness.home.join("ext/app.git");
    std::fs::create_dir_all(gitdir.parent().unwrap()).unwrap();
    let output = harness.git(
        &app,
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
    set_config(&harness, &app, "core.hooksPath", "tools/hooks");
    hook_runs_unguarded(&harness, &app, &app.join("tools/hooks"));
    std::fs::create_dir_all(app.join("tools/hooks")).unwrap();
    share(&harness, &[harness.root.as_path()]);

    let marker = plant_hook(&harness, &app.join("elsewhere/hooks"));
    link_in_place_of(&app.join("tools"), "elsewhere");

    link_is_taken_out(&harness, &app, &app.join("tools"), &marker);
}

#[test]
fn a_link_above_an_included_file_is_taken_out() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    // The user's own configuration includes a file two folders down.
    std::fs::create_dir_all(app.join("conf/git")).unwrap();
    std::fs::write(app.join("conf/git/extra.inc"), "[user]\n\tname = Someone\n").unwrap();
    set_config(&harness, &app, "include.path", "../conf/git/extra.inc");
    assert!(commit(&harness, &app, "first.txt").status.success());
    share(&harness, &[harness.root.as_path()]);

    // Another included file naming a hooks folder, behind a link where `conf` was.
    let hooks = app.join("elsewhere/hooks");
    let marker = plant_hook(&harness, &hooks);
    std::fs::create_dir_all(app.join("elsewhere/git")).unwrap();
    std::fs::write(
        app.join("elsewhere/git/extra.inc"),
        format!("[core]\n\thooksPath = {}\n", hooks.display()),
    )
    .unwrap();
    link_in_place_of(&app.join("conf"), "elsewhere");

    link_is_taken_out(&harness, &app, &app.join("conf"), &marker);
}
