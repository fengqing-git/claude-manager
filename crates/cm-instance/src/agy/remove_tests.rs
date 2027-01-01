//! Taking agy out, by the script that Linux runs.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Command, Output};

use super::remove::{removed, script};
use super::test_linux::{Linux, put, reason, said};
use crate::codex::install_tests::guest::{MV, names_in};

const NOTE: &str = "# Written by Claude Manager at every start\n";
/// Not ours, but beside it.
const OTHERS: [&str; 5] = [
    "/etc/cm/builds.json",
    "/usr/local/bin/codex",
    "/usr/local/lib/cm/codex/0.180.0/bin/codex",
    "/usr/local/libexec/cm/codex-settings",
    "/var/lib/cm/provisioned",
];
/// What the person wrote, and what is other programs' of Google's.
const THEIRS: [&str; 17] = [
    ".gemini/GEMINI.md",
    ".gemini/antigravity/mcp_oauth_tokens.json",
    ".gemini/antigravity-cli/keybindings.json",
    ".gemini/antigravity-cli/plugin_data/mine/notes.db",
    ".gemini/antigravity-cli/settings.json",
    ".gemini/antigravity-cli/settings.json.corrupted.1",
    ".gemini/antigravity-cli/skills/mine/SKILL.md",
    ".gemini/antigravity-cli/statusline.sh",
    ".gemini/antigravity-cli/themes/mine.yaml",
    ".gemini/config/config.json",
    ".gemini/config/hooks.json",
    ".gemini/config/mcp_config.json",
    ".gemini/config/plugins/mine/plugin.json",
    ".gemini/config/rules/mine.md",
    ".gemini/oauth_creds.json",
    ".gemini/skills/mine/SKILL.md",
    "project/.gemini/antigravity-cli/brain/one",
];
const RECORDS: [&str; 8] = [
    ".gemini/antigravity-cli/annotations/one.pbtxt",
    ".gemini/antigravity-cli/brain/one/.system_generated/logs/transcript.jsonl",
    ".gemini/antigravity-cli/conversation_summaries.db",
    ".gemini/antigravity-cli/conversation_summaries.db-wal",
    ".gemini/antigravity-cli/conversations/one.db",
    ".gemini/antigravity-cli/history.jsonl",
    ".gemini/antigravity-cli/implicit/one.pb",
    ".gemini/antigravity-cli/media_cas/one",
];
const WORK: &str = ".gemini/antigravity-cli/worktrees/one/main.rs";
/// What nobody knows whose it is, and the folder it is moved to.
const UNKNOWN: [&str; 3] = [
    ".hidden",
    "my-statusline.py",
    "sign_in_of_a_later_version/token",
];
const ASIDE: &str = ".gemini/removed-antigravity-cli";
/// Its sign-in, by the names it is known by, what agy makes again, and our plugin.
const GOES: [&str; 11] = [
    ".gemini/config/.claude-manager-0a1b2c/mcp_config.json",
    ".gemini/config/plugins/claude-manager/claude-manager.json",
    ".gemini/config/plugins/claude-manager/rules/claude-manager.md",
    ".gemini/antigravity-cli/plugin_data/claude-manager/state",
    ".gemini/antigravity-cli/antigravity-oauth-token",
    ".gemini/antigravity-cli/antigravity-oauth-token-unified-session",
    ".gemini/antigravity-cli/builtin/keep.txt",
    ".gemini/antigravity-cli/installation_id",
    ".gemini/antigravity-cli/log/acp-server-1.log",
    ".gemini/antigravity-cli/.settings.json.cm-a1B2c3",
    ".gemini/antigravity-oauth-token",
];

fn with_agy() -> Linux {
    let linux = Linux::new();
    linux.has("1.6.6");
    linux.write(
        "/usr/local/lib/cm/agy/.download/cadbc20a9404/piece-0001",
        "half",
    );
    for path in [
        "bin/agy",
        "libexec/cm/agy",
        "libexec/cm/agy-guard",
        "libexec/cm/agy-guard.py",
        "libexec/cm/agy-mcp",
        "libexec/cm/agy-plugin",
        "libexec/cm/agy-settings",
        "libexec/cm/agy-shell",
    ] {
        linux.write(&format!("/usr/local/{path}"), NOTE);
    }
    linux.write("/var/lib/cm/agy/key", "key=made-up-key\nend\n");
    for path in OTHERS {
        linux.write(path, "theirs");
    }
    for name in THEIRS.iter().chain(&RECORDS).chain(&GOES).chain([&WORK]) {
        put(&linux.home().join(name), name);
    }
    linux
}

fn remove(linux: &Linux, deletes_records: bool) -> Output {
    linux.run(&script(&linux.root(), &linux.user(), deletes_records), "")
}

/// Everything in the home folder, and everything else.
fn left(linux: &Linux) -> (Vec<String>, Vec<String>) {
    let home = linux.user().home;
    let home = home.strip_prefix(&linux.root()).unwrap();
    let home = format!("{}/", home.trim_start_matches('/'));
    let all = names_in(linux.root().as_ref());
    let (theirs, others): (Vec<_>, Vec<_>) =
        all.into_iter().partition(|name| name.starts_with(&home));
    let theirs = theirs.iter().map(|name| name[home.len()..].to_owned());
    (theirs.collect(), others)
}

fn sorted(lists: &[&[&str]]) -> Vec<String> {
    let mut all: Vec<_> = lists.concat().iter().map(|&name| name.to_owned()).collect();
    all.sort_unstable();
    all
}

#[test]
fn the_program_the_key_and_the_sign_in_go_and_conversations_as_asked() {
    for deletes_records in [false, true] {
        let linux = with_agy();
        // Another run finds nothing to do.
        for _ in 0..2 {
            let output = remove(&linux, deletes_records);
            assert!(output.status.success(), "{output:?}");
            assert_eq!(said(&output), "", "nothing was set aside");
            let (theirs, others) = left(&linux);
            let records: &[&str] = if deletes_records { &[] } else { &RECORDS };
            // What is not committed yet is nowhere else.
            assert_eq!(theirs, sorted(&[&THEIRS, records, &[WORK]]));
            assert_eq!(others, OTHERS.map(|path| path[1..].to_owned()));
        }
    }
}

#[test]
fn what_nobody_knows_whose_it_is_is_moved_and_not_deleted() {
    let linux = with_agy();
    for folder in [ASIDE.to_owned(), format!("{ASIDE}-2")] {
        for name in UNKNOWN {
            put(&linux.records(name), &folder);
        }
        let output = remove(&linux, true);
        assert!(output.status.success(), "{output:?}");
        let said = said(&output);
        assert_eq!(said, format!("set aside ~/{folder}\n"));
        assert_eq!(removed(&said).set_aside, Some(format!("~/{folder}")));
        for name in UNKNOWN {
            assert!(!linux.records(name).exists(), "{name}");
            let moved = linux.home().join(&folder).join(name);
            assert_eq!(fs::read_to_string(moved).unwrap(), folder);
        }
    }
    let mut expected = sorted(&[&THEIRS, &[WORK]]);
    for folder in [ASIDE.to_owned(), format!("{ASIDE}-2")] {
        expected.extend(UNKNOWN.map(|name| format!("{folder}/{name}")));
    }
    expected.sort_unstable();
    assert_eq!(left(&linux).0, expected);
}

#[test]
fn what_cannot_be_moved_stays_and_leaves_no_folder_behind() {
    let linux = with_agy();
    put(&linux.records(UNKNOWN[1]), "mine");
    linux.stand_in("mv", "exit 1\n");
    for _ in 0..2 {
        let output = remove(&linux, true);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(reason(&output).starts_with("cannot move all"), "{output:?}");
        assert!(linux.records(UNKNOWN[1]).exists());
        assert!(!linux.home().join(ASIDE).exists());
    }
}

#[test]
fn what_was_moved_before_something_that_cannot_be_stays_moved() {
    let linux = with_agy();
    for name in UNKNOWN {
        put(&linux.records(name), "mine");
    }
    let fails = "case $2 in */sign_in_of_*) echo \"mv: cannot move '$2': Not allowed\" >&2; exit 1 ;; esac\n";
    linux.stand_in("mv", &format!("{fails}{MV}"));
    let output = remove(&linux, true);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "cannot move all of what is beside agy's files: Not allowed\n",
        "nothing names a file of the person's"
    );
    let aside = linux.home().join(ASIDE);
    assert!(aside.join(UNKNOWN[1]).exists());
    assert!(linux.records(UNKNOWN[2]).exists());

    linux.stand_in("mv", MV);
    let output = remove(&linux, true);
    assert_eq!(said(&output), format!("set aside ~/{ASIDE}-2\n"));
    assert!(aside.join(UNKNOWN[1]).exists());
    let second = linux.home().join(format!("{ASIDE}-2"));
    assert!(second.join(UNKNOWN[2]).exists());
}

/// Google's other programs have it in common, and it can lead to the computer.
#[test]
fn the_folder_of_the_app_beside_it_is_not_entered() {
    let linux = with_agy();
    let there = linux.path("/srv/antigravity");
    let beside = linux.home().join(".gemini/antigravity");
    fs::create_dir_all(linux.path("/srv")).unwrap();
    fs::rename(&beside, &there).unwrap();
    symlink(&there, &beside).unwrap();
    assert!(remove(&linux, true).status.success());
    assert!(beside.join("mcp_oauth_tokens.json").exists());
}

#[test]
fn worktrees_without_a_file_go_with_the_conversations() {
    let linux = with_agy();
    fs::remove_file(linux.home().join(WORK)).unwrap();
    assert!(remove(&linux, true).status.success());
    assert!(!linux.records("worktrees").exists());
    assert_eq!(left(&linux).0, sorted(&[&THEIRS]));
}

#[test]
fn an_agy_of_the_persons_own_stays() {
    let linux = with_agy();
    linux.write("/usr/local/bin/agy", "#!/bin/sh\nexec mine\n");
    assert!(remove(&linux, true).status.success());
    assert!(linux.path("/usr/local/bin/agy").exists());
    assert!(!linux.path("/usr/local/lib/cm/agy").exists());
}

#[test]
fn a_plugin_of_the_persons_own_stays_under_our_name() {
    let linux = with_agy();
    let plugin = linux.home().join(".gemini/config/plugins/claude-manager");
    fs::remove_file(plugin.join("claude-manager.json")).unwrap();
    put(&plugin.join("plugin.json"), "theirs");
    assert!(remove(&linux, true).status.success());
    assert!(plugin.join("plugin.json").exists());
    let kept = linux.records("plugin_data/claude-manager/state");
    assert!(kept.exists());
}

#[test]
fn a_folder_that_is_somewhere_else_is_left_alone() {
    let linux = with_agy();
    let elsewhere = linux.path("/srv/gemini");
    fs::create_dir_all(linux.path("/srv")).unwrap();
    fs::rename(linux.home().join(".gemini"), &elsewhere).unwrap();
    symlink(&elsewhere, linux.home().join(".gemini")).unwrap();
    let before = names_in(linux.root().as_ref());
    let output = remove(&linux, true);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    assert!(reason(&output).contains("leads to another one"));
    assert_eq!(names_in(linux.root().as_ref()), before);

    // Without them agy goes, and that folder with its sign-in stays.
    let there = names_in(&elsewhere);
    let output = remove(&linux, false);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(names_in(&elsewhere), there);
    assert!(!linux.path("/usr/local/lib/cm/agy").exists());
    assert!(!linux.path("/var/lib/cm/agy").exists());
}

#[test]
fn what_somebody_mounted_there_is_left_alone() {
    let linux = with_agy();
    let place = linux.path("/usr/local/lib/cm/agy/1.6.6");
    let place = place.to_str().unwrap();
    let place = place.replace('\\', r"\134").replace(' ', r"\040");
    linux.write(
        "/proc/self/mountinfo",
        &format!("36 31 0:54 / {place} rw - virtiofs cm rw\n"),
    );
    let before = names_in(linux.root().as_ref());
    let output = remove(&linux, false);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(reason(&output).ends_with("another folder is mounted there"));
    assert_eq!(names_in(linux.root().as_ref()), before);
}

#[test]
fn whatever_runs_from_it_is_ended() {
    let linux = with_agy();
    let started = |program: &str| {
        let mut command = Command::new("/bin/sleep");
        command.arg("60");
        let child = cm_platform::spawn_std_child(&mut command).unwrap();
        let exe = linux.path(&format!("/proc/{}/exe", child.id()));
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        symlink(program, exe).unwrap();
        child
    };
    let program = linux.path("/usr/local/lib/cm/agy/1.6.2/agy (deleted)");
    let mut agy = started(program.to_str().unwrap());
    let mut other = started("/usr/bin/sleep");
    assert!(remove(&linux, false).status.success());
    assert!(agy.wait().unwrap().signal().is_some());
    assert!(other.try_wait().unwrap().is_none());
    other.kill().unwrap();
    other.wait().unwrap();
}

#[test]
fn a_home_that_is_not_the_persons_is_not_touched() {
    let linux = with_agy();
    let before = names_in(linux.root().as_ref());
    for home in ["", "/", "somewhere"] {
        let mut user = linux.user();
        user.home = home.into();
        let output = linux.run(&script(&linux.root(), &user, true), "");
        assert_eq!(output.status.code(), Some(1), "{home:?}: {output:?}");
        assert_eq!(names_in(linux.root().as_ref()), before);
    }
}
