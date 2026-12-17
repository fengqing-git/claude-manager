//! Paths a repository's own configuration names lead wherever links outside shared folders
//! send them, as git follows those links. Included files and hooks folders that end up in
//! the shared folder are guarded like the ones named there directly. Each test first shows
//! that git runs a hook planted there when nothing guards it.

use std::path::Path;

use cm_gitguard::ItemKind;

use crate::harness::{Harness, is_git_available};
use crate::planting::{
    hook_ran, hook_runs_unguarded, kinds, plant_hook, set_config, share, wait_for,
};

const QUIET: &str = "[user]\n\tname = Someone\n";
const NAMING: &str = "[user]\n\tname = Someone\n[core]\n\thooksPath = .githooks\n";

fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).unwrap();
}

/// Points the link at `at` somewhere else.
fn relink(target: &Path, at: &Path) {
    std::fs::remove_file(at).unwrap();
    link(target, at);
}

#[test]
fn a_file_a_repository_includes_through_a_link_outside_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    // The home folder links to team settings kept in the shared folder.
    harness.write("team/extra.inc", NAMING);
    link(&harness.path("team"), &harness.home.join("team"));
    set_config(&harness, &app, "include.path", "~/team/extra.inc");
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));
    harness.write("team/extra.inc", QUIET);

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    harness.write("team/extra.inc", NAMING);
    let is_reverted = || !harness.read("team/extra.inc").contains("hooksPath");
    wait_for(&harness, is_reverted);

    assert!(
        is_reverted(),
        "the included file still names the hooks folder"
    );
    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(kinds(&harness).contains(&ItemKind::Config));
}

#[test]
fn a_hooks_folder_a_repository_names_through_a_link_outside_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    let hooks = harness.path("team/hooks");
    link(&harness.path("team"), &harness.home.join("team"));
    set_config(&harness, &app, "core.hooksPath", "~/team/hooks");
    hook_runs_unguarded(&harness, &app, &hooks);
    std::fs::create_dir_all(&hooks).unwrap();

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    wait_for(&harness, || !hooks.join("pre-commit").exists());

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn a_link_a_repository_names_that_leads_elsewhere_later_is_followed_there() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("app");
    let at = harness.home.join("hooks");
    let (first, second) = (harness.path("hooks-a"), harness.path("hooks-b"));
    std::fs::create_dir_all(&first).unwrap();
    link(&first, &at);
    set_config(&harness, &app, "core.hooksPath", "~/hooks");
    // Unguarded, git runs a hook where the link leads once it leads elsewhere.
    relink(&second, &at);
    hook_runs_unguarded(&harness, &app, &second);
    relink(&first, &at);

    share(&harness, &[harness.root.as_path()]);
    // The account plants a hook where the link does not lead yet; then the user moves it.
    let marker = plant_hook(&harness, &second);
    harness.settle();
    relink(&second, &at);
    wait_for(&harness, || !second.join("pre-commit").exists());

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}
