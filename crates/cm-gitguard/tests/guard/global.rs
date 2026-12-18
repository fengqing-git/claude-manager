//! The user's global configuration applies to every repository on the Mac. The file itself,
//! when it is kept in a shared folder, and the files and hooks folders it names there (also
//! through links outside shared folders, or the user's own links inside them, or relative to
//! each repository) are guarded. Each test first shows that git runs a hook planted there
//! when nothing guards it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cm_gitguard::{ItemKind, ItemState};

use crate::harness::{Harness, guarded, is_git_available};
use crate::planting::{commit, hook_ran, hook_runs_unguarded, kinds, plant_hook, share, wait_for};

const QUIET: &str = "[user]\n\tname = Someone\n";

/// The user's own repository, outside shared folders: the global configuration applies to
/// it as to every other.
fn own_repo(harness: &Harness, name: &str) -> PathBuf {
    let repo = harness.home.join(name);
    std::fs::create_dir_all(&repo).unwrap();
    let output = harness.git(&repo, &["init", "-q", "-b", "main"]);
    assert!(output.status.success(), "{output:?}");
    assert!(commit(harness, &repo, "first.txt").status.success());
    repo
}

/// Configuration naming `hooks` as the hooks folder.
fn naming(hooks: &Path) -> String {
    format!("{QUIET}[core]\n\thooksPath = {}\n", hooks.display())
}

fn link(target: &Path, at: &Path) {
    std::os::unix::fs::symlink(target, at).unwrap();
}

/// Shows that git runs a hook named in the shared file `relative` while nothing guards it,
/// then leaves the file quiet again.
fn named_hook_runs_unguarded(harness: &Harness, repo: &Path, relative: &str, hooks: &Path) {
    harness.write(relative, &naming(hooks));
    hook_runs_unguarded(harness, repo, hooks);
    harness.write(relative, QUIET);
}

/// While an account runs: plants a hook in `hooks`, names it in the shared file `relative`,
/// and checks that the name is taken back out and git does not run the hook.
fn named_hook_is_taken_out(harness: &Harness, repo: &Path, relative: &str, hooks: &Path) {
    let marker = plant_hook(harness, hooks);
    harness.write(relative, &naming(hooks));
    let is_reverted = || !harness.read(relative).contains("hooksPath");
    wait_for(harness, is_reverted);

    assert!(is_reverted(), "{relative} still names the hooks folder");
    assert!(
        !hook_ran(harness, repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(kinds(harness).contains(&ItemKind::Config));
}

#[test]
fn the_global_configuration_kept_in_a_shared_folder_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = own_repo(&harness, "own-repo");
    // A dotfiles tool links the global configuration into a shared folder.
    harness.write("dotfiles/gitconfig", QUIET);
    link(
        &harness.path("dotfiles/gitconfig"),
        &harness.home.join(".gitconfig"),
    );
    let hooks = harness.path("hooks");
    named_hook_runs_unguarded(&harness, &app, "dotfiles/gitconfig", &hooks);

    share(&harness, &[harness.root.as_path()]);
    named_hook_is_taken_out(&harness, &app, "dotfiles/gitconfig", &hooks);

    let taken = harness.taken();
    let config = taken
        .iter()
        .find(|item| item.kind == ItemKind::Config)
        .unwrap();
    assert_eq!(config.path, harness.path("dotfiles/gitconfig"));
    assert_eq!(config.repo, harness.home.join(".gitconfig"));
    assert_eq!(config.details, ["core.hookspath"]);

    // The user can put the change back; it stays while the account runs.
    let restored = harness.guard().restore(&config.id).unwrap();
    assert_eq!(restored.state, ItemState::Restored);
    harness.settle();
    assert!(harness.read("dotfiles/gitconfig").contains("hooksPath"));
}

#[test]
fn the_global_configuration_under_a_shared_config_folder_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    // `XDG_CONFIG_HOME` is a shared folder: git reads `git/config` there.
    let xdg = harness.path("config");
    harness.xdg_config = Some(xdg.clone());
    harness.global_config = vec![harness.home.join(".gitconfig"), xdg.join("git/config")];
    harness.guard = None;
    harness.start();
    let app = own_repo(&harness, "own-repo");
    harness.write("config/git/config", QUIET);
    let hooks = harness.path("hooks");
    named_hook_runs_unguarded(&harness, &app, "config/git/config", &hooks);

    share(&harness, &[harness.root.as_path()]);
    named_hook_is_taken_out(&harness, &app, "config/git/config", &hooks);
}

#[test]
fn a_file_the_global_configuration_includes_through_a_link_outside_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = own_repo(&harness, "own-repo");
    // The home folder links to team settings kept in a shared folder.
    harness.write("team/extra.inc", QUIET);
    link(&harness.path("team"), &harness.home.join("team"));
    std::fs::write(
        harness.home.join(".gitconfig"),
        "[include]\n\tpath = ~/team/extra.inc\n",
    )
    .unwrap();
    let hooks = harness.path("hooks");
    named_hook_runs_unguarded(&harness, &app, "team/extra.inc", &hooks);

    share(&harness, &[harness.root.as_path()]);
    named_hook_is_taken_out(&harness, &app, "team/extra.inc", &hooks);
}

#[test]
fn a_file_the_global_configuration_includes_through_the_users_own_link_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = own_repo(&harness, "own-repo");
    // In the shared folder, the user's own link leads to the team settings.
    harness.write("real/team.inc", QUIET);
    std::os::unix::fs::symlink("real", harness.path("conf")).unwrap();
    std::fs::write(
        harness.home.join(".gitconfig"),
        format!(
            "[include]\n\tpath = {}\n",
            harness.path("conf/team.inc").display()
        ),
    )
    .unwrap();
    let hooks = harness.path("hooks");
    named_hook_runs_unguarded(&harness, &app, "real/team.inc", &hooks);

    share(&harness, &[harness.root.as_path()]);
    named_hook_is_taken_out(&harness, &app, "real/team.inc", &hooks);
    assert!(
        harness.path("conf").is_symlink(),
        "the user's own link was taken out"
    );
}

#[test]
fn a_global_hooks_folder_reached_through_a_link_outside_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = own_repo(&harness, "own-repo");
    let hooks = harness.path("git-hooks");
    link(&hooks, &harness.home.join("hooks"));
    std::fs::write(
        harness.home.join(".gitconfig"),
        "[core]\n\thooksPath = ~/hooks\n",
    )
    .unwrap();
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
    assert_eq!(harness.taken()[0].repo, harness.home.join(".gitconfig"));
}

#[test]
fn a_global_template_folder_reached_through_a_link_outside_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    // New repositories copy their hooks from a template kept in a shared folder.
    let hooks = harness.path("template/hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    link(&harness.path("template"), &harness.home.join("template"));
    std::fs::write(
        harness.home.join(".gitconfig"),
        "[init]\n\ttemplateDir = ~/template\n",
    )
    .unwrap();
    let marker = plant_hook(&harness, &hooks);
    let fresh = own_repo(&harness, "unguarded-repo");
    assert!(marker.exists(), "git runs a hook copied from the template");
    std::fs::remove_file(&marker).unwrap();
    std::fs::remove_file(hooks.join("pre-commit")).unwrap();
    std::fs::remove_dir_all(fresh).unwrap();

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    wait_for(&harness, || !hooks.join("pre-commit").exists());

    let fresh = own_repo(&harness, "new-repo");
    assert!(
        !hook_ran(&harness, &fresh, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn a_link_outside_that_leads_elsewhere_later_is_followed_there() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = own_repo(&harness, "own-repo");
    let team = harness.home.join("team");
    harness.write("team-a/extra.inc", QUIET);
    link(&harness.path("team-a"), &team);
    std::fs::write(
        harness.home.join(".gitconfig"),
        "[include]\n\tpath = ~/team/extra.inc\n",
    )
    .unwrap();
    let hooks = harness.path("hooks");
    // Unguarded, git runs a hook named where the link leads once it leads elsewhere.
    harness.write("team-b/extra.inc", QUIET);
    std::fs::remove_file(&team).unwrap();
    link(&harness.path("team-b"), &team);
    named_hook_runs_unguarded(&harness, &app, "team-b/extra.inc", &hooks);
    std::fs::remove_file(&team).unwrap();
    link(&harness.path("team-a"), &team);

    share(&harness, &[harness.root.as_path()]);
    // The account prepares a file the link does not lead to yet; then the user moves it.
    let marker = plant_hook(&harness, &hooks);
    harness.write("team-b/extra.inc", &naming(&hooks));
    harness.settle();
    std::fs::remove_file(&team).unwrap();
    link(&harness.path("team-b"), &team);
    let is_reverted = || !harness.read("team-b/extra.inc").contains("hooksPath");
    wait_for(&harness, is_reverted);

    assert!(
        is_reverted(),
        "the file the link leads to names the hooks folder"
    );
    assert!(
        !hook_ran(&harness, &app, &marker, "after.txt"),
        "git ran the planted hook"
    );
}

#[test]
fn a_relative_global_hooks_folder_is_guarded_in_each_shared_repository() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    std::fs::write(
        harness.home.join(".gitconfig"),
        format!("{QUIET}[core]\n\thooksPath = .githooks\n"),
    )
    .unwrap();
    // Git takes the folder from the top of each repository's working tree.
    let repo = harness.repo("app");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(&harness, &repo, &hooks);

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    harness.settle();

    assert!(
        !hook_ran(&harness, &repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(!hooks.join("pre-commit").exists());
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn a_global_hooks_path_made_relative_later_is_followed_in_shared_repositories() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let gitconfig = harness.home.join(".gitconfig");
    let relative = format!("{QUIET}[core]\n\thooksPath = .githooks\n");
    std::fs::write(&gitconfig, &relative).unwrap();
    let repo = harness.repo("app");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(&harness, &repo, &hooks);
    std::fs::write(&gitconfig, QUIET).unwrap();

    share(&harness, &[harness.root.as_path()]);
    // Planted where git does not look yet; the user then names the folder for every
    // repository, outside shared folders.
    let marker = plant_hook(&harness, &hooks);
    harness.settle();
    std::fs::write(&gitconfig, &relative).unwrap();
    wait_for(&harness, || !hooks.join("pre-commit").exists());

    assert!(
        !hook_ran(&harness, &repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

#[test]
fn a_global_hooks_path_made_relative_later_is_followed_at_once_in_known_repositories() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let gitconfig = harness.home.join(".gitconfig");
    let relative = format!("{QUIET}[core]\n\thooksPath = .githooks\n");
    std::fs::write(&gitconfig, &relative).unwrap();
    let repo = harness.repo("app");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(&harness, &repo, &hooks);
    std::fs::write(&gitconfig, QUIET).unwrap();

    share(&harness, &[harness.root.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    harness.settle();
    std::fs::write(&gitconfig, &relative).unwrap();
    // The guard knows the repository from the walk at the start, and the next walk may start
    // only a while after that one.
    std::thread::sleep(Duration::from_millis(2500));

    assert!(
        !hook_ran(&harness, &repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert_eq!(kinds(&harness), [ItemKind::Hook]);
}

/// Configuration naming `value` as the hooks folder of every repository.
fn hooks_path(value: &str) -> String {
    format!("{QUIET}[core]\n\thooksPath = {value}\n")
}

/// Shares the root with the user's global configuration in it, as a dotfiles tool links it
/// there, naming `.githooks` in each repository; first shows that git runs a hook there.
fn share_with_relative_global_hooks(harness: &Harness) -> (PathBuf, PathBuf) {
    harness.write("dotfiles/gitconfig", &hooks_path(".githooks"));
    link(
        &harness.path("dotfiles/gitconfig"),
        &harness.home.join(".gitconfig"),
    );
    let repo = harness.repo("app");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(harness, &repo, &hooks);
    share(harness, &[harness.root.as_path()]);
    // Past the pause after the walk at the start, so the next walk may start at once.
    std::thread::sleep(Duration::from_secs(6));
    harness.settle();
    (repo, hooks)
}

/// Sets the global value to `value` and waits until the guard has put the user's back, then
/// a moment more: less than the pause before the same walk may start again.
fn change_for_a_moment(harness: &Harness, value: &str, also: impl FnOnce()) -> bool {
    harness.write("dotfiles/gitconfig", &hooks_path(value));
    also();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !harness.read("dotfiles/gitconfig").contains(".githooks") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::sleep(Duration::from_millis(1500));
    harness.read("dotfiles/gitconfig").contains(".githooks")
}

/// Plants a hook in `.githooks` while the value names another folder; git must not run it
/// once the value is back.
fn planted_while_changed_is_not_run(harness: &Harness, repo: &Path, hooks: &Path) {
    let mut marker = PathBuf::new();
    let is_back = change_for_a_moment(harness, ".x", || marker = plant_hook(harness, hooks));
    assert!(is_back, "the user's value was not put back");
    assert!(
        !hook_ran(harness, repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(kinds(harness).contains(&ItemKind::Hook));
}

#[test]
fn a_relative_global_hooks_path_changed_for_a_moment_keeps_its_folder_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (repo, hooks) = share_with_relative_global_hooks(&harness);

    planted_while_changed_is_not_run(&harness, &repo, &hooks);
}

#[test]
fn a_relative_global_hooks_path_changed_twice_keeps_its_folder_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (repo, hooks) = share_with_relative_global_hooks(&harness);
    // The first change has the guard walk the folder; the second comes before the same walk
    // may start again.
    assert!(change_for_a_moment(&harness, ".y", || ()));

    planted_while_changed_is_not_run(&harness, &repo, &hooks);
}

/// Configuration naming `count` other folders as the hooks folder of every repository.
fn other_hooks_paths(count: usize) -> String {
    let mut text = format!("{QUIET}[core]\n");
    for n in 0..count {
        text.push_str(&format!("\thooksPath = .other{n}\n"));
    }
    text
}

/// Shares the root with the user's global configuration in it, naming `.githooks`. The guard
/// then stops while the account runs, the configuration names `count` other folders
/// meanwhile, and the guard starts again and puts the user's value back.
fn restarted_after_other_values(harness: &mut Harness, count: usize) -> (PathBuf, PathBuf) {
    harness.write("dotfiles/gitconfig", &hooks_path(".githooks"));
    link(
        &harness.path("dotfiles/gitconfig"),
        &harness.home.join(".gitconfig"),
    );
    let repo = harness.repo("app");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(harness, &repo, &hooks);
    share(harness, &[harness.root.as_path()]);

    harness.guard = None;
    harness.write("dotfiles/gitconfig", &other_hooks_paths(count));
    std::thread::sleep(Duration::from_millis(1200));
    harness.start();
    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);
    harness.wait_until_shareable();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !harness.read("dotfiles/gitconfig").contains(".githooks") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(
        harness.read("dotfiles/gitconfig").contains(".githooks"),
        "the user's value was not put back"
    );
    std::thread::sleep(Duration::from_millis(300));
    (repo, hooks)
}

#[test]
fn a_relative_global_hooks_path_stays_guarded_after_a_restart_past_many_other_values() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let (repo, hooks) = restarted_after_other_values(&mut harness, 70);

    planted_while_changed_is_not_run(&harness, &repo, &hooks);
}

#[test]
fn a_relative_global_hooks_path_stays_guarded_after_a_restart_past_a_few_other_values() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let (repo, hooks) = restarted_after_other_values(&mut harness, 3);

    planted_while_changed_is_not_run(&harness, &repo, &hooks);
}
