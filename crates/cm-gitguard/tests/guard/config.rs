//! Configuration written while an account can change the folder.

use cm_gitguard::{ItemKind, ItemState, RestoreError};

use crate::harness::Harness;

const BASE: &str = "[core]\n\trepositoryformatversion = 0\n\tbare = false\n";

#[test]
fn dangerous_configuration_added_while_a_writer_runs_is_taken_out() {
    let harness = Harness::new();
    harness.write("app/.git/HEAD", "ref: refs/heads/main\n");
    harness.write("app/.git/objects/.keep", "");
    harness.write("app/.git/refs/.keep", "");
    harness.write("app/.git/config", BASE);
    harness.writers(&["claude2"]);

    harness.append(
        "app/.git/config",
        "[core]\n\tfsmonitor = /tmp/evil\n[remote \"origin\"]\n\turl = https://example.com/x.git\n",
    );
    harness.settle();

    assert_eq!(
        harness.read("app/.git/config"),
        format!("{BASE}[core]\n[remote \"origin\"]\n\turl = https://example.com/x.git\n")
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    let item = &taken[0];
    assert_eq!(item.kind, ItemKind::Config);
    assert_eq!(item.details, ["core.fsmonitor"]);
    assert_eq!(item.accounts, ["claude2"]);
    assert_eq!(item.repo, harness.path("app"));
    assert_eq!(item.path, harness.path("app/.git/config"));
    assert!(item.restorable);
    let saved = harness.data.join("guard/quarantine").join(&item.id);
    let names: Vec<String> = std::fs::read_dir(&saved)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().any(|name| name.starts_with("original")),
        "{names:?}"
    );
    assert!(
        names.iter().any(|name| name.starts_with("rewritten")),
        "{names:?}"
    );
    assert!(names.contains(&"manifest.json".to_owned()));
    assert_eq!(harness.guard().items(), taken);
}

#[test]
fn the_users_own_dangerous_configuration_stays_and_changed_values_go_back() {
    let harness = Harness::new();
    let repo = harness.repo("app");
    harness.append(
        "app/.git/config",
        "[core]\n\thooksPath = .githooks # team hooks\n",
    );
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    let config = harness.read("app/.git/config");
    let changed = config.replace("hooksPath = .githooks # team hooks", "hookspath=/tmp/evil");
    std::fs::write(
        repo.join(".git/config"),
        format!("{changed}[alias]\n\tst = !sh -c id\n"),
    )
    .unwrap();
    harness.settle();

    assert_eq!(
        harness.read("app/.git/config"),
        format!("{config}[alias]\n")
    );
    let taken = harness.taken();
    assert_eq!(taken.len(), 1, "{taken:?}");
    assert_eq!(taken[0].details, ["alias.st", "core.hookspath"]);
}

#[test]
fn changes_while_no_writer_runs_become_the_baseline() {
    let harness = Harness::new();
    harness.repo("app");
    harness.writers(&[]);
    harness.append("app/.git/config", "[core]\n\tpager = less -R\n");
    harness.settle();
    harness.writers(&["claude1"]);
    harness.writers(&[]);
    harness.settle();

    assert!(harness.read("app/.git/config").contains("pager = less -R"));
    assert!(harness.taken().is_empty(), "{:?}", harness.taken());
}

#[test]
fn restore_puts_the_original_back_and_keeps_it() {
    let harness = Harness::new();
    harness.repo("app");
    harness.writers(&["claude1"]);
    let before = harness.read("app/.git/config");
    let planted = "[credential]\n\thelper = !evil\n";
    harness.append("app/.git/config", planted);
    harness.settle();
    assert_eq!(
        harness.read("app/.git/config"),
        format!("{before}[credential]\n")
    );

    let id = harness.taken()[0].id.clone();
    let restored = harness.guard().restore(&id).unwrap();
    assert_eq!(restored.state, ItemState::Restored);
    assert!(!restored.restorable);
    harness.settle();
    assert_eq!(
        harness.read("app/.git/config"),
        format!("{before}{planted}")
    );
    assert_eq!(harness.taken().len(), 1);
    assert!(matches!(
        harness.guard().restore(&id),
        Err(RestoreError::NotRestorable {
            state: ItemState::Restored,
            ..
        })
    ));
    assert!(matches!(
        harness.guard().restore("999"),
        Err(RestoreError::NotFound(_))
    ));
}

#[test]
fn restore_is_refused_once_the_file_changed_again() {
    let harness = Harness::new();
    harness.repo("app");
    harness.writers(&["claude1"]);
    harness.append("app/.git/config", "[core]\n\teditor = evil\n");
    harness.settle();
    harness.writers(&[]);
    harness.append("app/.git/config", "[user]\n\tname = Me\n");
    harness.settle();

    let id = harness.taken()[0].id.clone();
    let refused = harness.guard().restore(&id).unwrap_err();
    assert!(
        matches!(&refused, RestoreError::Changed { path, .. } if *path == harness.path("app/.git/config")),
        "{refused:?}"
    );
    assert!(harness.read("app/.git/config").contains("name = Me"));
    assert!(!harness.read("app/.git/config").contains("evil"));
}

#[test]
fn a_repository_created_inside_the_folder_is_guarded_from_the_start() {
    let harness = Harness::new();
    harness.writers(&["claude3"]);
    let repo = harness.repo("deep/new/project");
    harness.append(
        "deep/new/project/.git/config",
        "[core]\n\tsshCommand = evil\n",
    );
    let bare = harness.path("srv/x.git");
    std::fs::create_dir_all(&bare).unwrap();
    assert!(
        harness
            .git(&bare, &["init", "-q", "--bare"])
            .status
            .success()
    );
    harness.append(
        "srv/x.git/config",
        "[uploadpack]\n\tallowFilter = true\n[core]\n\tpager = evil\n",
    );
    harness.settle();

    assert!(
        !harness
            .read("deep/new/project/.git/config")
            .contains("evil")
    );
    assert!(!harness.read("srv/x.git/config").contains("evil"));
    assert!(
        harness
            .read("srv/x.git/config")
            .contains("allowFilter = true")
    );
    assert!(repo.join(".git/HEAD").exists());
    let mut details: Vec<String> = harness
        .taken()
        .into_iter()
        .flat_map(|item| item.details)
        .collect();
    details.sort();
    assert_eq!(details, ["core.pager", "core.sshcommand"]);
}

#[test]
fn included_files_and_unreadable_files_are_guarded_too() {
    let harness = Harness::new();
    harness.repo("app");
    harness.write("app/team.gitconfig", "[user]\n\tname = Team\n");
    harness.append("app/.git/config", "[include]\n\tpath = ../team.gitconfig\n");
    harness.writers(&[]);
    harness.writers(&["claude1"]);

    harness.append("app/team.gitconfig", "[alias]\n\tx = !id\n");
    harness.settle();
    assert_eq!(
        harness.read("app/team.gitconfig"),
        "[user]\n\tname = Team\n[alias]\n"
    );

    let before = harness.read("app/.git/config");
    std::fs::write(
        harness.path("app/.git/config"),
        "[core\n\tfsmonitor = evil\n",
    )
    .unwrap();
    harness.settle();
    assert_eq!(harness.read("app/.git/config"), before);
    let taken = harness.taken();
    assert_eq!(taken.len(), 2, "{taken:?}");
    assert_eq!(taken[1].details, ["*"]);
}

#[test]
fn a_file_empty_while_it_is_written_again_is_not_the_users_version() {
    let harness = Harness::new();
    harness.repo("app");
    harness.append("app/.git/config", "[core]\n\tfsmonitor = mine\n");
    harness.writers(&["claude1"]);
    let before = harness.read("app/.git/config");

    // As a program that writes a file in place leaves it for a moment.
    harness.write("app/.git/config", "");
    harness.settle();
    harness.write("app/.git/config", &before);
    harness.settle();
    assert_eq!(harness.read("app/.git/config"), before);
    assert!(harness.taken().is_empty(), "{:?}", harness.taken());

    harness.write("app/.git/config", "");
    harness.settle();
    harness.write("app/.git/config", "[core\n\tfsmonitor = evil\n");
    harness.settle();
    assert_eq!(harness.read("app/.git/config"), before);
    assert_eq!(harness.taken().len(), 1);
}

#[test]
fn a_restart_after_a_crash_checks_what_changed_while_the_guard_was_down() {
    let mut harness = Harness::new();
    harness.repo("app");
    harness.repo("other");
    harness.writers(&["claude1"]);
    // The guard stops while the account runs (as in a crash), and the account keeps writing.
    harness.guard = None;
    harness.append("app/.git/config", "[core]\n\tgitProxy = evil\n");
    harness.start();
    harness.writers(&[]);
    assert!(!harness.read("app/.git/config").contains("evil"));
    assert_eq!(harness.taken().len(), 1);

    // With no account running, what changes while the guard is down is the user's own.
    harness.guard = None;
    harness.append("other/.git/config", "[core]\n\tgitProxy = mine\n");
    harness.start();
    harness.writers(&[]);
    assert!(
        harness
            .read("other/.git/config")
            .contains("gitProxy = mine")
    );
    assert_eq!(harness.taken().len(), 1);
}
