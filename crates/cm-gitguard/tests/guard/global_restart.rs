//! A relative `core.hooksPath` of the user's in the global configuration counts for as long as
//! an account runs, however many other values the account writes: also when the guard starts
//! again meanwhile and reads the user's value through the user's own links in a shared folder,
//! or from a file it has no baseline of yet. What an account wrote, or reaches through a link
//! of its own, never counts as the user's. Each test first shows that git runs a hook planted
//! there when nothing guards it.

use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_gitguard::ItemKind;
use jiff::Timestamp;
use serde_json::Value;

use crate::harness::{Harness, guarded, is_git_available};
use crate::planting::{hook_ran, hook_runs_unguarded, plant_hook, share};

const QUIET: &str = "[user]\n\tname = Someone\n";
/// More values than the guard remembers of those that are not the user's.
const MANY: usize = 70;

/// Configuration naming `value` as the hooks folder of every repository.
fn hooks_path(value: &str) -> String {
    format!("{QUIET}[core]\n\thooksPath = {value}\n")
}

/// Configuration naming `count` other folders, of which git uses the last.
fn other_hooks_paths(count: usize) -> String {
    let mut text = format!("{QUIET}[core]\n");
    for n in 0..count {
        text.push_str(&format!("\thooksPath = .other{n}\n"));
    }
    text
}

/// Has the home folder's configuration include these files of the shared folder.
fn include_from_home(harness: &Harness, files: &[&str]) {
    let mut text = String::from("[include]\n");
    for file in files {
        text.push_str(&format!("\tpath = {}\n", harness.path(file).display()));
    }
    std::fs::write(harness.home.join(".gitconfig"), text).unwrap();
}

/// Puts a finished file at `relative` in one step: the guard never reads half of one.
fn replace(harness: &Harness, relative: &str, contents: &str) {
    let draft = harness.home.join("draft");
    std::fs::write(&draft, contents).unwrap();
    std::fs::rename(&draft, harness.path(relative)).unwrap();
}

/// Puts a link to `target` in the place of the file at `relative`, in one step.
fn replace_with_link(harness: &Harness, relative: &str, target: &str) {
    let draft = harness.home.join("draft");
    symlink(target, &draft).unwrap();
    std::fs::rename(&draft, harness.path(relative)).unwrap();
}

/// Waits for what the guard does on its own, long enough for a busy Mac; says whether it came.
fn comes(is_done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !is_done() {
        if Instant::now() > deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

/// Waits until the guard has handled every change made so far. Unlike `settle`, this does not
/// wait for a walk that is due only later: git runs what that one would take out until then.
fn wait_until_handled(harness: &Harness) {
    let hooks = harness.path("fence/.git/hooks");
    plant_hook(harness, &hooks);
    assert!(
        comes(|| !hooks.join("pre-commit").exists()),
        "a hook in a repository's own hooks folder was left there"
    );
}

/// Starts the guard again while the account still runs.
fn start_again(harness: &mut Harness) {
    harness.start();
    harness
        .guard()
        .set_folders(vec![guarded(&harness.root, &["claude1"])]);
    harness.wait_until_shareable();
}

/// The hooks folder git uses in `repo`.
fn hooks_folder_in_use(harness: &Harness, repo: &Path) -> String {
    let output = harness.git(repo, &["config", "core.hooksPath"]);
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn is_taken_from(harness: &Harness, hooks: &Path) -> bool {
    harness
        .taken()
        .iter()
        .any(|item| item.kind == ItemKind::Hook && item.path == hooks)
}

/// The user's value is in the shared file `relative`. The guard stops while the account runs,
/// `count` other values are written there meanwhile, and the guard starts again and puts the
/// user's back. Then the account changes it for a moment and plants a hook in the user's
/// folder: git must not run it once the value is back.
fn stays_guarded_after_a_restart(harness: &mut Harness, relative: &str, count: usize) {
    let repo = harness.repo("app");
    harness.repo("fence");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(harness, &repo, &hooks);
    share(harness, &[harness.root.as_path()]);

    harness.guard = None;
    harness.write(relative, &other_hooks_paths(count));
    start_again(harness);
    let harness = &*harness;
    let is_back = || harness.read(relative).contains(".githooks");
    assert!(comes(is_back), "the user's value was not put back");
    harness.settle();

    // A value the guard knows by now: it has no reason to walk the whole folder again.
    replace(harness, relative, &hooks_path(".other0"));
    let marker = plant_hook(harness, &hooks);
    assert!(comes(is_back), "the user's value was not put back");
    wait_until_handled(harness);

    assert_eq!(hooks_folder_in_use(harness, &repo), ".githooks");
    assert!(
        !hook_ran(harness, &repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(is_taken_from(harness, &hooks));
}

/// Puts the user's value behind the user's own link to the file, as a dotfiles tool sets it up.
fn link_to_the_file(harness: &Harness) -> &'static str {
    let file = "dotfiles/real/gitconfig";
    harness.write(file, &hooks_path(".githooks"));
    let link = harness.path("dotfiles/gitconfig");
    symlink("real/gitconfig", &link).unwrap();
    symlink(&link, harness.home.join(".gitconfig")).unwrap();
    file
}

#[test]
fn a_value_behind_the_users_own_link_stays_guarded_after_a_restart_past_many_others() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let file = link_to_the_file(&harness);

    stays_guarded_after_a_restart(&mut harness, file, MANY);
}

#[test]
fn a_value_behind_the_users_own_link_stays_guarded_after_a_restart_past_a_few_others() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let file = link_to_the_file(&harness);

    stays_guarded_after_a_restart(&mut harness, file, 3);
}

#[test]
fn a_value_in_a_folder_the_user_linked_stays_guarded_after_a_restart_past_many_others() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let file = "real-dotfiles/gitconfig";
    harness.write(file, &hooks_path(".githooks"));
    symlink("real-dotfiles", harness.path("dotfiles")).unwrap();
    include_from_home(&harness, &["dotfiles/gitconfig"]);

    stays_guarded_after_a_restart(&mut harness, file, MANY);
}

/// Shares the root with the user's global configuration in it, naming `.githooks`; first shows
/// that git runs a hook from the last of many folders once `change` was made to it.
fn share_dotfiles(harness: &Harness, change: impl Fn()) -> PathBuf {
    harness.write("dotfiles/gitconfig", &hooks_path(".githooks"));
    symlink(
        harness.path("dotfiles/gitconfig"),
        harness.home.join(".gitconfig"),
    )
    .unwrap();
    let repo = harness.repo("app");
    change();
    hook_runs_unguarded(harness, &repo, &repo.join(format!(".other{}", MANY - 1)));
    replace(harness, "dotfiles/gitconfig", &hooks_path(".githooks"));
    harness.writers(&["claude1"]);
    repo
}

/// Whether the guard forgot the last of many values that are gone again. It remembers the first
/// ones of an account's, so a hook in the first folder is taken out; one in the last stays,
/// unless that value was taken as the user's.
fn last_value_is_forgotten(harness: &Harness, repo: &Path) -> bool {
    let first = repo.join(".other0");
    let last = repo.join(format!(".other{}", MANY - 1));
    // Until the guard has read the configuration again, the last value still counts.
    comes(|| {
        plant_hook(harness, &last);
        plant_hook(harness, &first);
        assert!(
            comes(|| !first.join("pre-commit").exists()),
            "the first value was not remembered"
        );
        harness.settle();
        last.join("pre-commit").exists()
    })
}

#[test]
fn values_in_the_place_of_a_link_leading_out_are_not_taken_as_the_users() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    // The user's file is in no shared folder; only the link to it is.
    let private = harness.home.join("private");
    std::fs::write(&private, hooks_path(".githooks")).unwrap();
    let link = harness.path("dotfiles/gitconfig");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(&private, &link).unwrap();
    symlink(&link, harness.home.join(".gitconfig")).unwrap();
    let repo = harness.repo("app");
    harness.writers(&["claude1"]);

    replace(&harness, "dotfiles/theirs", &other_hooks_paths(MANY));
    replace_with_link(&harness, "dotfiles/gitconfig", "theirs");
    let is_back = || std::fs::read_link(&link).is_ok_and(|target| target == private);
    assert!(comes(is_back), "the user's link was not put back");

    assert!(
        last_value_is_forgotten(&harness, &repo),
        "a value behind the account's link was taken as the user's"
    );
}

/// While an account runs, `change` puts a link of its own in the place of the user's file. The
/// user's file comes back, and what git read through the link does not count as the user's.
fn values_behind_the_link_are_not_the_users(harness: &Harness, change: impl Fn()) {
    let repo = share_dotfiles(harness, &change);
    change();
    let file = harness.path("dotfiles/gitconfig");
    let is_back = || file.symlink_metadata().is_ok_and(|meta| meta.is_file());
    assert!(comes(is_back), "the user's file was not put back");
    assert_eq!(
        harness.read("dotfiles/gitconfig"),
        hooks_path(".githooks"),
        "not the user's file"
    );

    assert!(
        last_value_is_forgotten(harness, &repo),
        "a value behind the account's link was taken as the user's"
    );
}

#[test]
fn values_behind_a_link_of_the_accounts_are_not_taken_as_the_users() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();

    values_behind_the_link_are_not_the_users(&harness, || {
        replace(&harness, "dotfiles/theirs", &other_hooks_paths(MANY));
        replace_with_link(&harness, "dotfiles/gitconfig", "theirs");
    });
}

#[test]
fn older_values_behind_a_link_of_the_accounts_are_not_taken_as_the_users() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let harness = Harness::new();
    // The user's, and not changed since, but no configuration git reads.
    harness.write("samples/gitconfig", &other_hooks_paths(MANY));

    values_behind_the_link_are_not_the_users(&harness, || {
        replace_with_link(&harness, "dotfiles/gitconfig", "../samples/gitconfig");
    });
    let start = harness.epoch_start(&harness.root);
    assert!(last_change(&harness.path("samples")) < start);
    assert!(last_change(&harness.path("samples/gitconfig")) < start);
}

/// When what is at `path` last changed, as the system notes it.
fn last_change(path: &Path) -> Timestamp {
    let meta = path.symlink_metadata().unwrap();
    Timestamp::new(meta.ctime(), i32::try_from(meta.ctime_nsec()).unwrap()).unwrap()
}

/// The record of the shared folder on disk, with the file it is in.
fn record(harness: &Harness) -> (PathBuf, Value) {
    std::fs::read_dir(harness.data.join("guard/folders"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|file| {
            file.extension()
                .is_some_and(|extension| extension == "json")
        })
        .find_map(|file| {
            let record: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            (record["path"].as_str() == harness.root.to_str()).then_some((file, record))
        })
        .expect("a record of the shared folder")
}

fn has_baseline(harness: &Harness, relative: &str) -> bool {
    let (_, record) = record(harness);
    let path = harness.path(relative);
    record["files"].get(path.to_str().unwrap()).is_some()
}

/// While the guard is stopped: leaves the file at `relative` without a baseline, as when the
/// configuration names it for the first time, and the epoch as it is.
fn forget_baseline(harness: &Harness, relative: &str) {
    assert!(has_baseline(harness, relative));
    let (file, mut record) = record(harness);
    let path = harness.path(relative);
    let files = record["files"].as_object_mut().unwrap();
    files.remove(path.to_str().unwrap());
    std::fs::write(file, serde_json::to_vec(&record).unwrap()).unwrap();
    assert!(!has_baseline(harness, relative));
}

#[test]
fn a_value_without_a_baseline_yet_stays_guarded_after_a_restart_past_many_others() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    harness.write("first/gitconfig", QUIET);
    harness.write("team/gitconfig", &hooks_path(".githooks"));
    include_from_home(&harness, &["first/gitconfig", "team/gitconfig"]);
    let repo = harness.repo("app");
    harness.repo("fence");
    let hooks = repo.join(".githooks");
    hook_runs_unguarded(&harness, &repo, &hooks);
    harness.writers(&["claude1"]);

    harness.guard = None;
    forget_baseline(&harness, "team/gitconfig");
    let start = harness.epoch_start(&harness.root);
    assert!(last_change(&harness.path("team")) < start);
    assert!(last_change(&harness.path("team/gitconfig")) < start);
    // Git reads these, and so does the guard, before the user's value.
    harness.write("first/gitconfig", &other_hooks_paths(MANY));
    harness.append("app/.git/config", "[core]\n\tpager = evil\n");
    harness.wait_until_told();

    // The guard waits at the first change it reports: it has read the configuration once, and
    // the account changes the user's value before anything else happens.
    let reports = Arc::clone(&harness.reports);
    let held = reports.lock().unwrap();
    let before = harness.reported();
    start_again(&mut harness);
    assert!(
        comes(|| harness.reported() > before),
        "nothing was put back"
    );
    replace(&harness, "team/gitconfig", &hooks_path(".other0"));
    let is_undone = || !harness.read("team/gitconfig").contains(".other0");
    assert!(comes(is_undone), "the account's value was left there");
    drop(held);
    harness.settle();

    let marker = plant_hook(&harness, &hooks);
    wait_until_handled(&harness);
    replace(&harness, "team/gitconfig", &hooks_path(".githooks"));
    assert_eq!(hooks_folder_in_use(&harness, &repo), ".githooks");
    assert!(
        !hook_ran(&harness, &repo, &marker, "after.txt"),
        "git ran the planted hook"
    );
    assert!(is_taken_from(&harness, &hooks));
}

#[test]
fn values_an_account_wrote_where_no_baseline_is_yet_are_not_taken_as_the_users() {
    if !is_git_available() {
        eprintln!("skipped: no /usr/bin/git");
        return;
    }
    let mut harness = Harness::new();
    let change = |harness: &Harness| {
        replace(harness, "dotfiles/gitconfig", &other_hooks_paths(MANY));
    };
    let repo = share_dotfiles(&harness, || change(&harness));

    harness.guard = None;
    forget_baseline(&harness, "dotfiles/gitconfig");
    change(&harness);
    start_again(&mut harness);
    let is_undone = || !harness.read("dotfiles/gitconfig").contains(".other");
    assert!(comes(is_undone), "the account's values were left there");

    assert!(
        last_value_is_forgotten(&harness, &repo),
        "a value the account wrote was taken as the user's"
    );
}
