//! Hooks folders and included files that a repository's own configuration names in another
//! shared folder, or by way of files and links in no shared folder, are guarded where they
//! are: against the accounts that can change that folder, for as long as the configuration
//! names them. So are those that several repositories or working trees reach through one file.
//! Each test first shows that git runs a hook planted there when nothing guards it.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use cm_gitguard::{Item, ItemKind};

use crate::harness::{Harness, guarded, is_git_available};
use crate::planting::{
    commit, hook_runs_unguarded, kinds, plant_hook, set_config, share, wait_for,
};

const QUIET: &str = "[user]\n\tname = Someone\n";
/// Names a hooks folder at the top of each working tree it is read for.
const RELATIVE: &str = "[core]\n\thooksPath = .githooks\n";

/// Configuration naming `hooks` as the hooks folder.
fn naming(hooks: &Path) -> String {
    format!("[core]\n\thooksPath = {}\n", hooks.display())
}

/// Adds to a file in a single write: the guard may read it at any moment.
fn append(path: &Path, text: &str) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// A repository in `work` whose configuration names the folder `hooks`, written as `value`.
fn repo_naming(harness: &Harness, value: &str, hooks: &Path) -> PathBuf {
    let app = harness.repo("work/app");
    set_config(harness, &app, "core.hooksPath", value);
    hook_runs_unguarded(harness, &app, hooks);
    app
}

/// Guards these folders with an account running from the start, as when the user shares one
/// with it.
fn share_while_running(harness: &Harness, folders: &[&Path]) {
    let list = folders
        .iter()
        .map(|folder| guarded(folder, &["claude1"]))
        .collect();
    harness.guard().set_folders(list);
    harness.wait_until_shareable();
    harness.settle();
}

/// Guards `work`, which no running account can change, and `tools`, which these can.
fn tools_writers(harness: &Harness, writers: &[&str]) {
    harness.guard().set_folders(vec![
        guarded(&harness.path("work"), &[]),
        guarded(&harness.path("tools"), writers),
    ]);
    harness.wait_until_shareable();
    harness.settle();
}

fn commits_without_hook(harness: &Harness, repo: &Path, marker: &Path, file: &str) {
    let output = commit(harness, repo, file);
    assert!(output.status.success(), "{output:?}");
    assert!(
        !marker.exists(),
        "git ran the planted hook in {}",
        repo.display()
    );
}

/// Waits for the hook planted in `hooks` to be taken out, checks that git in `repo` does not
/// run it, and returns its item, the only one.
fn taken_hook(harness: &Harness, repo: &Path, hooks: &Path, marker: &Path) -> Item {
    wait_for(harness, || !hooks.join("pre-commit").exists());

    commits_without_hook(harness, repo, marker, "after.txt");
    let mut taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    let item = taken.remove(0);
    assert_eq!(item.kind, ItemKind::Hook);
    assert_eq!(item.path, hooks);
    assert_eq!(item.repo, repo);
    assert_eq!(item.details, ["pre-commit"]);
    item
}

/// A repository in `work` includes a file in `tools`, which names a hooks folder there. Once
/// `start` has both guarded with an account running, the account plants a hook and adds to the
/// file: both are undone, and what the user wrote stays.
fn included_file_is_guarded(start: impl FnOnce(&Harness, &Path, &Path)) {
    let harness = Harness::new();
    let app = harness.repo("work/app");
    let (work, tools) = (harness.path("work"), harness.path("tools"));
    let (team, hooks) = (tools.join("team.gitconfig"), tools.join("git-hooks"));
    let own = naming(&hooks);
    harness.write("tools/team.gitconfig", &own);
    set_config(&harness, &app, "include.path", team.to_str().unwrap());
    hook_runs_unguarded(&harness, &app, &hooks);

    start(&harness, &work, &tools);
    let marker = plant_hook(&harness, &hooks);
    append(&team, "\tfsmonitor = /tmp/evil\n");
    wait_for(&harness, || {
        !hooks.join("pre-commit").exists() && harness.read("tools/team.gitconfig") == own
    });

    commits_without_hook(&harness, &app, &marker, "after.txt");
    assert_eq!(harness.read("tools/team.gitconfig"), own);
    assert_eq!(kinds(&harness), [ItemKind::Config, ItemKind::Hook]);
    for item in harness.taken() {
        let (path, detail) = match item.kind {
            ItemKind::Config => (&team, "core.fsmonitor"),
            _ => (&hooks, "pre-commit"),
        };
        assert_eq!(item.path, *path);
        assert_eq!(item.details, [detail]);
        assert_eq!(item.folder, tools);
        assert_eq!(item.repo, app);
        assert_eq!(item.accounts, ["claude1"]);
    }
}

/// `name` has the repository take its hooks from the folder it is given. An account plants a
/// hook in a folder in `tools` that nothing names yet; then the user names that one.
fn folder_named_later_is_guarded(harness: &Harness, app: &Path, name: impl Fn(&Path)) {
    let (first, second) = (harness.path("tools/hooks-a"), harness.path("tools/hooks-b"));
    name(&second);
    hook_runs_unguarded(harness, app, &second);
    name(&first);

    tools_writers(harness, &[]);
    tools_writers(harness, &["claude2"]);
    let marker = plant_hook(harness, &second);
    harness.settle();
    assert!(
        second.join("pre-commit").exists(),
        "taken out while nothing named its folder"
    );
    name(&second);
    let item = taken_hook(harness, app, &second, &marker);

    assert_eq!(item.folder, harness.path("tools"));
    assert_eq!(item.accounts, ["claude2"]);
}

/// Whether the guard has seen that the configuration file `config` in `folder` holds nothing
/// dangerous: its record of the folder, saved about once a second, lists what it approved.
fn is_known_quiet(harness: &Harness, folder: &Path, config: &Path) -> bool {
    std::fs::read_dir(harness.data.join("guard/folders"))
        .unwrap()
        .filter_map(|entry| std::fs::read(entry.ok()?.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .any(|record| {
            record["path"].as_str() == folder.to_str()
                && record["files"][config.to_str().unwrap()]["approved"]
                    .as_array()
                    .is_some_and(Vec::is_empty)
        })
}

#[test]
fn hooks_a_repository_names_in_another_shared_folder_are_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (work, tools) = (harness.path("work"), harness.path("tools"));
    let hooks = tools.join("git-hooks");
    let app = repo_naming(&harness, hooks.to_str().unwrap(), &hooks);
    harness.write("tools/git-hooks/pre-push", "#!/bin/sh\n");

    share(&harness, &[work.as_path(), tools.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    let item = taken_hook(&harness, &app, &hooks, &marker);

    assert_eq!(item.folder, tools);
    assert_eq!(item.accounts, ["claude1"]);
    assert!(
        hooks.join("pre-push").exists(),
        "the user's own hook was taken out"
    );
}

#[test]
fn a_file_a_repository_includes_from_another_shared_folder_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    included_file_is_guarded(|harness, work, tools| share(harness, &[work, tools]));
}

#[test]
fn hooks_named_through_a_link_outside_are_guarded_in_another_shared_folder() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let (work, tools) = (harness.path("work"), harness.path("tools"));
    let hooks = tools.join("hooks");
    symlink(&tools, harness.home.join("tools")).unwrap();
    let app = repo_naming(&harness, "~/tools/hooks", &hooks);

    share(&harness, &[work.as_path(), tools.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    let item = taken_hook(&harness, &app, &hooks, &marker);

    assert_eq!(item.folder, tools);
    assert_eq!(item.accounts, ["claude1"]);
}

#[test]
fn hooks_named_by_an_included_file_outside_are_guarded_in_the_repository() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("work/app");
    let hooks = app.join(".githooks");
    std::fs::write(harness.home.join(".gitconfig-work"), RELATIVE).unwrap();
    set_config(&harness, &app, "include.path", "~/.gitconfig-work");
    hook_runs_unguarded(&harness, &app, &hooks);

    let work = harness.path("work");
    share(&harness, &[work.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    let item = taken_hook(&harness, &app, &hooks, &marker);

    assert_eq!(item.folder, work);
    assert_eq!(item.accounts, ["claude1"]);
}

#[test]
fn a_shared_file_included_by_way_of_a_file_outside_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("work/app");
    let extra = harness.path("work/team/extra.inc");
    std::fs::write(
        harness.home.join(".gitconfig-work"),
        format!("[include]\n\tpath = {}\n", extra.display()),
    )
    .unwrap();
    set_config(&harness, &app, "include.path", "~/.gitconfig-work");
    harness.write("work/team/extra.inc", RELATIVE);
    hook_runs_unguarded(&harness, &app, &app.join(".githooks"));
    harness.write("work/team/extra.inc", QUIET);

    let work = harness.path("work");
    share(&harness, &[work.as_path()]);
    let marker = plant_hook(&harness, &app.join(".githooks"));
    append(&extra, RELATIVE);
    let is_reverted = || !harness.read("work/team/extra.inc").contains("hooksPath");
    wait_for(&harness, is_reverted);

    assert!(
        is_reverted(),
        "the included file still names the hooks folder"
    );
    commits_without_hook(&harness, &app, &marker, "after.txt");
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].kind, ItemKind::Config);
    assert_eq!(taken[0].path, extra);
    assert_eq!(taken[0].details, ["core.hookspath"]);
    assert_eq!(taken[0].folder, work);
    assert_eq!(taken[0].repo, app);
    assert_eq!(taken[0].accounts, ["claude1"]);
}

#[test]
fn a_folder_shared_after_the_repository_naming_it_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    included_file_is_guarded(|harness, work, tools| {
        share_while_running(harness, &[work]);
        share_while_running(harness, &[work, tools]);
    });
}

#[test]
fn a_folder_shared_before_the_repository_naming_it_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    included_file_is_guarded(|harness, work, tools| {
        share_while_running(harness, &[tools]);
        share_while_running(harness, &[work, tools]);
    });
}

#[test]
fn a_hooks_folder_the_repository_no_longer_names_is_left_alone() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let hooks = harness.path("tools/git-hooks");
    let app = repo_naming(&harness, hooks.to_str().unwrap(), &hooks);
    tools_writers(&harness, &[]);
    tools_writers(&harness, &["claude2"]);
    let marker = plant_hook(&harness, &hooks);
    taken_hook(&harness, &app, &hooks, &marker);

    // The user takes the setting out: from then on git does not look there.
    let output = harness.git(&app, &["config", "--unset", "core.hooksPath"]);
    assert!(output.status.success(), "{output:?}");
    let (work, config) = (harness.path("work"), app.join(".git/config"));
    let is_seen = || is_known_quiet(&harness, &work, &config);
    wait_for(&harness, is_seen);
    assert!(is_seen(), "the guard did not notice the change");
    let marker = plant_hook(&harness, &hooks);
    harness.settle();

    assert!(
        hooks.join("pre-commit").exists(),
        "a file git does not run was taken out"
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    commits_without_hook(&harness, &app, &marker, "later.txt");
}

#[test]
fn a_hooks_folder_only_an_account_named_is_left_alone_once_that_is_undone() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("work/app");
    harness.write("tools/notes.txt", "mine\n");
    let (work, tools) = (harness.path("work"), harness.path("tools"));
    let hooks = tools.join("git-hooks");
    share(&harness, &[work.as_path(), tools.as_path()]);

    // The account changes both folders: the setting first, then what it leads to.
    set_config(&harness, &app, "core.hooksPath", hooks.to_str().unwrap());
    let is_undone = || !harness.read("work/app/.git/config").contains("hooksPath");
    wait_for(&harness, is_undone);
    assert!(is_undone(), "the repository still names the hooks folder");
    let marker = plant_hook(&harness, &hooks);
    harness.settle();

    assert!(
        hooks.join("pre-commit").exists(),
        "a file git does not run was taken out"
    );
    commits_without_hook(&harness, &app, &marker, "after.txt");
    assert_eq!(kinds(&harness), [ItemKind::Config]);
}

#[test]
fn hooks_are_guarded_while_no_account_can_change_the_repository_naming_them() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let hooks = harness.path("tools/git-hooks");
    let app = repo_naming(&harness, hooks.to_str().unwrap(), &hooks);

    tools_writers(&harness, &[]);
    tools_writers(&harness, &["claude2"]);
    let marker = plant_hook(&harness, &hooks);
    let item = taken_hook(&harness, &app, &hooks, &marker);

    assert_eq!(item.folder, harness.path("tools"));
    assert_eq!(item.accounts, ["claude2"]);
}

#[test]
fn a_hooks_folder_the_repository_names_later_is_guarded_at_once() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("work/app");
    folder_named_later_is_guarded(&harness, &app, |hooks| {
        set_config(&harness, &app, "core.hooksPath", hooks.to_str().unwrap());
    });
}

#[test]
fn a_hooks_folder_an_included_file_outside_names_later_is_guarded() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let app = harness.repo("work/app");
    set_config(&harness, &app, "include.path", "~/.gitconfig-work");
    folder_named_later_is_guarded(&harness, &app, |hooks| {
        std::fs::write(harness.home.join(".gitconfig-work"), naming(hooks)).unwrap();
    });
}

#[test]
fn a_hook_planted_in_another_shared_folder_while_the_guard_was_stopped_is_taken_out() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let hooks = harness.path("tools/git-hooks");
    let app = repo_naming(&harness, hooks.to_str().unwrap(), &hooks);
    tools_writers(&harness, &[]);
    tools_writers(&harness, &["claude2"]);

    // The guard stops while the account runs (as in a crash), and the account keeps writing.
    harness.guard = None;
    let marker = plant_hook(&harness, &hooks);
    harness.start();
    // No account runs any more. After the check that closes `tools`, what is in it counts as
    // the user's, so that check must already know what the repository in `work` names.
    tools_writers(&harness, &[]);
    let item = taken_hook(&harness, &app, &hooks, &marker);

    assert_eq!(item.folder, harness.path("tools"));
    assert_eq!(item.accounts, ["claude2"]);
}

#[test]
fn hooks_named_by_an_included_file_are_guarded_in_a_linked_worktree_too() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    let main = harness.repo("work/main-repo");
    assert!(commit(&harness, &main, "app.txt").status.success());
    let tree = harness.path("work/feature");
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
    // Git reads the main repository's configuration, and what it includes, for both trees.
    harness.write("work/main-repo/.gitconfig", RELATIVE);
    set_config(&harness, &main, "include.path", "../.gitconfig");
    let hooks = tree.join(".githooks");
    hook_runs_unguarded(&harness, &tree, &hooks);

    let work = harness.path("work");
    share(&harness, &[work.as_path()]);
    let marker = plant_hook(&harness, &hooks);
    let item = taken_hook(&harness, &tree, &hooks, &marker);

    assert_eq!(item.folder, work);
    assert_eq!(item.accounts, ["claude1"]);
}

#[test]
fn hooks_named_through_the_users_own_link_are_guarded_in_every_repository_including_it() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    harness.write("work/team/real.gitconfig", RELATIVE);
    let link = harness.path("work/team/hooks.gitconfig");
    symlink("real.gitconfig", &link).unwrap();
    let repos = [harness.repo("work/first"), harness.repo("work/second")];
    for repo in &repos {
        set_config(&harness, repo, "include.path", link.to_str().unwrap());
        hook_runs_unguarded(&harness, repo, &repo.join(".githooks"));
    }
    // So that the guard meets both repositories in the same walk.
    harness.wait_until_told();

    let work = harness.path("work");
    share(&harness, &[work.as_path()]);
    let markers = repos
        .each_ref()
        .map(|repo| plant_hook(&harness, &repo.join(".githooks")));
    wait_for(&harness, || {
        repos
            .iter()
            .all(|repo| !repo.join(".githooks/pre-commit").exists())
    });

    for (repo, marker) in repos.iter().zip(&markers) {
        commits_without_hook(&harness, repo, marker, "after.txt");
    }
    assert_eq!(kinds(&harness), [ItemKind::Hook, ItemKind::Hook]);
    let mut taken: Vec<(PathBuf, PathBuf)> = harness
        .taken()
        .into_iter()
        .map(|item| (item.repo, item.path))
        .collect();
    taken.sort();
    let expected = repos.map(|repo| {
        let hooks = repo.join(".githooks");
        (repo, hooks)
    });
    assert_eq!(taken, expected);
}
