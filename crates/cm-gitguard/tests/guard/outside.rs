//! Configuration git reads through a `.git` file leading out of the shared folder: a git
//! folder kept elsewhere, or a worktree's folder in another shared folder. Hooks folders and
//! included files it names in shared folders are guarded like a repository's own; while the
//! guard cannot read it, the `.git` file is taken out. Each test first shows that git runs a
//! hook planted there when nothing guards it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_gitguard::{ItemKind, Report};

use crate::harness::{Harness, guarded, is_git_available};
use crate::planting::{
    commit, hook_ran, hook_runs_unguarded, kinds, plant_hook, set_config, share, wait_for,
};

/// A repository at `relative` whose git folder is `outside` in the home folder, as
/// `git init --separate-git-dir` makes it.
fn separate_repo(harness: &Harness, relative: &str, outside: &str) -> PathBuf {
    let tree = harness.path(relative);
    let gitdir = harness.home.join(outside);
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
    tree
}

fn failures_about(harness: &Harness, file: &Path) -> usize {
    harness
        .failures()
        .iter()
        .filter(|report| matches!(report, Report::Failed { path, .. } if path == file))
        .count()
}

#[test]
fn hooks_named_by_a_separate_git_folder_are_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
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
    assert_eq!(taken[0].repo, app);
}

#[test]
fn a_relative_global_hooks_folder_is_guarded_for_a_separate_git_folder() {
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
    let app = separate_repo(&harness, "app", "ext/app.git");
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    harness.settle();

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].path, app.join(".githooks"));
    assert_eq!(taken[0].repo, app);
}

#[test]
fn a_global_hooks_path_made_relative_later_is_followed_at_once_for_a_separate_git_folder() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let gitconfig = harness.home.join(".gitconfig");
    let relative = "[core]\n\thooksPath = .githooks\n";
    std::fs::write(&gitconfig, relative).unwrap();
    let app = separate_repo(&harness, "app", "ext/app.git");
    let hooks = app.join(".githooks");
    hook_runs_unguarded(&harness, &app, &hooks);
    std::fs::write(&gitconfig, "[user]\n\tname = Someone\n").unwrap();

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    harness.settle();
    std::fs::write(&gitconfig, relative).unwrap();
    // The guard read the configuration behind the `.git` file in the walk at the start, and
    // the next walk may start only a while after that one.
    std::thread::sleep(Duration::from_millis(2500));

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].path, hooks);
}

#[test]
fn hooks_named_by_the_main_repository_are_guarded_in_a_worktree_shared_alone() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let main = harness.repo("main-repo");
    assert!(commit(&harness, &main, "app.txt").status.success());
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
    set_config(&harness, &main, "core.hooksPath", ".githooks");
    hook_runs_unguarded(&harness, &tree, &tree.join(".githooks"));

    share(&harness, &[main.as_path(), tree.as_path()]);
    let marker = plant_hook(&harness, &tree.join(".githooks"));
    harness.settle();

    assert!(
        !hook_ran(&harness, &tree, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(!tree.join(".githooks/pre-commit").exists());
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Hook);
    assert_eq!(taken[0].path, tree.join(".githooks"));
}

#[test]
fn files_included_from_outside_and_the_hooks_they_name_are_guarded_where_they_are_shared() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
    let team = harness.path("team");
    let hooks = team.join("hooks");
    harness.write(
        "team/team.gitconfig",
        &format!("[core]\n\thooksPath = {}\n", hooks.display()),
    );
    harness.write("app/.gitconfig.local", "[user]\n\tname = Me\n");
    let config = harness.home.join("ext/app.git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[include]\n\tpath = {}\n\tpath = {}\n",
        team.join("team.gitconfig").display(),
        app.join(".gitconfig.local").display(),
    ));
    std::fs::write(&config, text).unwrap();
    hook_runs_unguarded(&harness, &app, &hooks);

    // The included files sit in the repository's own folder and in another shared folder.
    share(&harness, &[app.as_path(), team.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    let planted = "[core]\n\tfsmonitor = /tmp/evil\n";
    harness.append("team/team.gitconfig", planted);
    harness.append("app/.gitconfig.local", planted);
    harness.settle();

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(!hooks.join("pre-commit").exists());
    assert!(!harness.read("team/team.gitconfig").contains("fsmonitor"));
    assert!(harness.read("team/team.gitconfig").contains("hooksPath"));
    assert!(!harness.read("app/.gitconfig.local").contains("fsmonitor"));
    assert_eq!(
        kinds(&harness),
        [ItemKind::Config, ItemKind::Config, ItemKind::Hook]
    );
}

#[test]
fn an_included_file_saved_again_just_before_an_account_starts_keeps_the_users_settings() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
    let team = harness.path("team");
    let hooks = team.join("hooks");
    let own = format!("[core]\n\thooksPath = {}\n", hooks.display());
    harness.write("team/team.gitconfig", &own);
    let config = harness.home.join("ext/app.git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[include]\n\tpath = {}\n",
        team.join("team.gitconfig").display()
    ));
    std::fs::write(&config, text).unwrap();
    hook_runs_unguarded(&harness, &app, &hooks);
    // Changes made just before a folder is watched can still come in as its events; a second
    // later they no longer do, and the guard knows the file only from its first look.
    std::thread::sleep(Duration::from_secs(1));

    // Shared while no account can write: what the file holds is the user's.
    let folders = [app.as_path(), team.as_path()];
    harness
        .guard()
        .set_folders(folders.iter().map(|folder| guarded(folder, &[])).collect());
    harness.wait_until_shareable();
    harness.settle();
    // Saved again unchanged right before an account can write, so the change falls in the
    // second an epoch reaches back to, ahead of its event.
    harness.write("team/team.gitconfig", &own);
    harness.guard().set_folders(
        folders
            .iter()
            .map(|folder| guarded(folder, &["claude1"]))
            .collect(),
    );
    harness.wait_until_shareable();
    harness.settle();

    assert_eq!(harness.read("team/team.gitconfig"), own);
    assert!(harness.taken().is_empty(), "{:?}", harness.taken());
    let marker = plant_hook(&harness, &hooks);
    harness.settle();
    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(!hooks.join("pre-commit").exists());
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn a_git_file_is_taken_out_while_the_configuration_behind_it_cannot_be_read() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
    set_config(&harness, &app, "core.hooksPath", ".githooks");
    let config = harness.home.join("ext/app.git/config");
    let readable = std::fs::read_to_string(&config).unwrap();
    // Git reads a configuration file of any size; the guard reads up to 1 MiB.
    let padding = format!("# {}\n", "-".repeat(1021)).repeat(1100);
    std::fs::write(&config, format!("{readable}{padding}")).unwrap();
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));
    let pointer = harness.read("app/.git");

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    harness.settle();

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    let dotgit = app.join(".git");
    assert!(!dotgit.exists(), "the guard took the .git file out");
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Link);
    assert_eq!(taken[0].path, dotgit);
    assert_eq!(failures_about(&harness, &config), 1);

    // Put back by the user, it is taken out again while the guard still cannot read it.
    harness.guard().restore(&taken[0].id).unwrap();
    wait_for(&harness, || harness.taken().len() == 2);
    assert!(
        !hook_ran(&harness, &app, &marker, "again.txt"),
        "git ran the planted hook"
    );
    assert!(!dotgit.exists());
    assert_eq!(failures_about(&harness, &config), 2);

    // Once it can be read, the user's .git file stays and the hook planted meanwhile is out.
    std::fs::write(&config, &readable).unwrap();
    let second = harness.taken()[1].clone();
    assert_eq!(second.kind, ItemKind::Link);
    harness.guard().restore(&second.id).unwrap();
    wait_for(&harness, || !app.join(".githooks/pre-commit").exists());
    assert!(
        !hook_ran(&harness, &app, &marker, "readable.txt"),
        "git ran the planted hook"
    );
    assert_eq!(harness.read("app/.git"), pointer);
    assert_eq!(
        kinds(&harness),
        [ItemKind::Hook, ItemKind::Link, ItemKind::Link]
    );
}

#[test]
fn a_changed_configuration_outside_is_read_again() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
    set_config(&harness, &app, "core.hooksPath", ".githooks");
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));
    let output = harness.git(&app, &["config", "--unset", "core.hooksPath"]);
    assert!(output.status.success(), "{output:?}");

    share(&harness, &[harness.root.as_path()]);
    // The user names a hooks folder while an account runs; one planted there is taken out.
    set_config(&harness, &app, "core.hooksPath", ".githooks");
    let marker = plant_hook(&harness, &app.join(".githooks"));
    wait_for(&harness, || !app.join(".githooks/pre-commit").exists());

    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn links_outside_shared_folders_on_the_way_to_configuration_are_followed() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
    set_config(&harness, &app, "include.path", "~/.gitconfig-work");
    // Kept by a dotfiles tool: the git folder's configuration and the file it includes are
    // links to files elsewhere in the home folder.
    let dotfiles = harness.home.join("dotfiles");
    std::fs::create_dir_all(&dotfiles).unwrap();
    let config = harness.home.join("ext/app.git/config");
    std::fs::rename(&config, dotfiles.join("app.gitconfig")).unwrap();
    std::os::unix::fs::symlink(dotfiles.join("app.gitconfig"), &config).unwrap();
    std::fs::write(
        dotfiles.join("work.gitconfig"),
        "[core]\n\thooksPath = .githooks\n",
    )
    .unwrap();
    std::os::unix::fs::symlink(
        "dotfiles/work.gitconfig",
        harness.home.join(".gitconfig-work"),
    )
    .unwrap();
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));
    let pointer = harness.read("app/.git");

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    wait_for(&harness, || !app.join(".githooks/pre-commit").exists());

    assert_eq!(
        harness.read("app/.git"),
        pointer,
        "the .git file was taken out"
    );
    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn a_file_included_through_a_link_outside_is_guarded_where_it_is_shared() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = separate_repo(&harness, "app", "ext/app.git");
    // The home folder links to team settings kept in a shared folder.
    let team = harness.path("team");
    let quiet = "[user]\n\tname = Someone\n";
    let naming = format!("{quiet}[core]\n\thooksPath = .githooks\n");
    harness.write("team/extra.inc", &naming);
    std::os::unix::fs::symlink(&team, harness.home.join("team")).unwrap();
    set_config(&harness, &app, "include.path", "~/team/extra.inc");
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));
    harness.write("team/extra.inc", quiet);
    let pointer = harness.read("app/.git");

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    harness.write("team/extra.inc", &naming);
    let is_reverted = || !harness.read("team/extra.inc").contains("hooksPath");
    wait_for(&harness, is_reverted);

    assert!(
        is_reverted(),
        "the included file still names the hooks folder"
    );
    assert_eq!(
        harness.read("app/.git"),
        pointer,
        "the .git file was taken out"
    );
    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(kinds(&harness).contains(&ItemKind::Config));
}
