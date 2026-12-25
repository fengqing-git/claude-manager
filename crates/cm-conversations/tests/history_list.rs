//! An account's recent conversations: the list cases of the guest's `test_history.py`, and
//! pages of the contract's list.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs::{self, File};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use cm_chat_proto::{ChatListEntry, InstanceId};
use cm_conversations::history::{HistoryError, LinuxOnly, ListPage, ListSource, list};
use cm_conversations::{Folder, Rules};
use common::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";

fn instance() -> InstanceId {
    INSTANCE.parse().unwrap()
}

fn source(folders: &[&Path]) -> ListSource {
    ListSource {
        instance: instance(),
        folders: folders.iter().map(|folder| folder.to_path_buf()).collect(),
        rules: Rules::default(),
        linux_only: Vec::new(),
    }
}

fn session(folder: &Path, key: &str, records: &[Value], seconds: Option<u64>) -> PathBuf {
    let path = folder.join(format!("{key}.jsonl"));
    fs::write(&path, lines(records)).unwrap();
    if let Some(seconds) = seconds {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(at)
            .unwrap();
    }
    path
}

fn later() -> Instant {
    Instant::now() + Duration::from_secs(10)
}

fn page(folder: &Path) -> ListPage {
    list(&[source(&[folder])], None, None, later()).unwrap()
}

fn titles(entries: &[ChatListEntry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.title.as_str()).collect()
}

#[test]
fn title_prefers_a_given_name_then_the_generated_one_then_the_first_prompt() {
    let scratch = scratch();
    let folder = scratch.path();
    session(
        folder,
        KEY,
        &[user("a", None, json!("first   prompt\nline"))],
        None,
    );
    assert_eq!(titles(&page(folder).recent), ["first prompt"]);
    let first = user("a", None, json!("first"));
    let ai = |title: &str| json!({"type": "ai-title", "aiTitle": title});
    session(folder, KEY, &[first.clone(), ai("Old"), ai("New")], None);
    assert_eq!(titles(&page(folder).recent), ["New"]);
    let custom = json!({"type": "custom-title", "customTitle": "Mine"});
    session(folder, KEY, &[first, custom, ai("New")], None);
    assert_eq!(titles(&page(folder).recent), ["Mine"]);
}

#[test]
fn title_leaves_out_what_the_person_did_not_type() {
    let scratch = scratch();
    let text = "<pasted_content id=\"b191\">\nTraceback\n</pasted_content>\n幫我看";
    session(scratch.path(), KEY, &[user("a", None, json!(text))], None);
    assert_eq!(titles(&page(scratch.path()).recent), ["幫我看"]);
    // Nothing else tells what it is about.
    let text = "\n\n<pasted_content id=\"b191\">\n---\n</pasted_content id=\"b191\">\n";
    session(scratch.path(), KEY, &[user("a", None, json!(text))], None);
    assert_eq!(titles(&page(scratch.path()).recent), ["---"]);
}

#[test]
fn reads_the_title_claude_code_keeps_and_whether_a_person_gave_it() {
    let scratch = scratch();
    let folder = scratch.path();
    let first = user("a", None, json!("first"));
    write(folder, std::slice::from_ref(&first), b"");
    assert_eq!(open(folder).cli_title(), (None, false));
    assert_eq!(open(folder).title().as_deref(), Some("first"));
    let ai = json!({"type": "ai-title", "aiTitle": "Made up"});
    write(folder, &[first.clone(), ai], b"");
    assert_eq!(open(folder).cli_title(), (Some("Made up"), false));
    let custom = json!({"type": "custom-title", "customTitle": "Mine"});
    let later_ai = json!({"type": "ai-title", "aiTitle": "Later"});
    write(folder, &[first, custom, later_ai], b"");
    assert_eq!(open(folder).cli_title(), (Some("Mine"), true));
}

#[test]
fn title_ignores_the_same_words_inside_a_conversation() {
    let scratch = scratch();
    let decoy = user("b", Some("a"), json!("talking about \"ai-title\" here"));
    let records = [
        user("a", None, json!("first")),
        json!({"type": "ai-title", "aiTitle": "Real"}),
        decoy,
    ];
    session(scratch.path(), KEY, &records, None);
    assert_eq!(titles(&page(scratch.path()).recent), ["Real"]);
    write(scratch.path(), &records, b"");
    assert_eq!(open(scratch.path()).cli_title(), (Some("Real"), false));
}

#[test]
fn a_session_of_commands_claude_answered_goes_by_the_command() {
    let scratch = scratch();
    let folder = scratch.path();
    let text = "<command-message>code-review</command-message>\n\
        <command-name>/code-review</command-name>\n<command-args>the login</command-args>";
    let asked = user("a", None, json!(text));
    let answered = assistant("b", Some("a"), json!([text_block("Two things.")]));
    session(folder, KEY, &[asked.clone(), answered.clone()], None);
    assert_eq!(titles(&page(folder).recent), ["/code-review the login"]);
    let meanwhile = said_meanwhile("c", "b", "and the docs");
    let records = [asked.clone(), answered.clone(), meanwhile];
    session(folder, KEY, &records, None);
    assert_eq!(titles(&page(folder).recent), ["/code-review the login"]);
    let ai = json!({"type": "ai-title", "aiTitle": "Login review"});
    session(folder, KEY, &[asked, answered, ai], None);
    assert_eq!(titles(&page(folder).recent), ["Login review"]);
}

#[test]
fn a_session_that_begins_with_a_large_picture_goes_by_the_words_beside_it() {
    let scratch = scratch();
    let folder = scratch.path();
    let picture = json!({"type": "image", "source": {"data": "A".repeat(1536 * 1024)}});
    for (words, title) in [
        ("[Image #1] Why is this red?", "Why is this red?"),
        ("[Image #1] ?!", "?!"),
    ] {
        let first = user("a", None, json!([text_block(words), picture]));
        session(folder, KEY, &[first], None);
        assert_eq!(titles(&page(folder).recent), [title]);
    }
}

#[test]
fn a_session_nobody_wrote_in_is_left_out() {
    let scratch = scratch();
    let setup = with(user("a", None, json!("setup")), "isMeta", json!(true));
    session(
        scratch.path(),
        KEY,
        &[json!({"type": "mode", "mode": "default"}), setup],
        None,
    );
    session(
        scratch.path(),
        OTHER,
        &[user(
            "b",
            None,
            json!("<command-name>/model</command-name>"),
        )],
        None,
    );
    assert_eq!(page(scratch.path()).recent, []);
}

#[test]
fn lists_newest_first_and_only_real_session_files() {
    let scratch = scratch();
    let folder = scratch.path();
    session(folder, KEY, &[user("a", None, json!("older"))], Some(1000));
    session(
        folder,
        OTHER,
        &[user("b", None, json!("newer"))],
        Some(2000),
    );
    fs::write(
        folder.join("notes.jsonl"),
        lines(&[user("c", None, json!("not a session"))]),
    )
    .unwrap();
    let elsewhere = folder.join("elsewhere.txt");
    fs::write(&elsewhere, lines(&[user("d", None, json!("linked"))])).unwrap();
    symlink(
        &elsewhere,
        folder.join("bbbbbbbb-2222-4333-8444-555555555555.jsonl"),
    )
    .unwrap();
    let found = page(folder);
    assert_eq!(titles(&found.recent), ["newer", "older"]);
    assert_eq!(found.recent[0].updated_at.as_millisecond(), 2000 * 1000);
    assert_eq!((found.cursor, found.is_partial), (None, false));
}

#[test]
fn marks_a_session_that_only_ever_ran_headless() {
    let scratch = scratch();
    let folder = scratch.path();
    let sdk = |record| with(record, "entrypoint", json!("sdk-cli"));
    let records = [
        sdk(user("a", None, json!("Call the tool exactly once"))),
        sdk(assistant("b", Some("a"), json!([text_block("ok")]))),
    ];
    session(folder, KEY, &records, None);
    assert!(page(folder).recent[0].is_headless);
    // Started at a terminal, by Claude Desktop, or by a CLI too old to say: shown as before.
    for entrypoint in [Some("cli"), Some("claude-desktop"), None] {
        let mut record = user("a", None, json!("hello"));
        if let Some(entrypoint) = entrypoint {
            record["entrypoint"] = json!(entrypoint);
        }
        session(folder, KEY, &[record], None);
        assert!(!page(folder).recent[0].is_headless, "{entrypoint:?}");
    }
}

#[test]
fn a_headless_session_taken_up_at_a_terminal_later_is_shown() {
    let scratch = scratch();
    let records = [
        with(
            user("a", None, json!("run this")),
            "entrypoint",
            json!("sdk-cli"),
        ),
        with(
            assistant("b", Some("a"), json!([text_block("done")])),
            "entrypoint",
            json!("sdk-cli"),
        ),
        with(
            user("c", Some("b"), json!("and now this")),
            "entrypoint",
            json!("cli"),
        ),
    ];
    session(scratch.path(), KEY, &records, None);
    assert!(!page(scratch.path()).recent[0].is_headless);
}

#[test]
fn only_the_records_own_entrypoint_counts() {
    let scratch = scratch();
    let words = "the log said {\"entrypoint\":\"cli\"} somewhere";
    let records = [
        with(
            user("a", None, json!("run this")),
            "entrypoint",
            json!("sdk-cli"),
        ),
        with(
            assistant("b", Some("a"), json!([text_block(words)])),
            "entrypoint",
            json!("sdk-cli"),
        ),
    ];
    session(scratch.path(), KEY, &records, None);
    assert!(page(scratch.path()).recent[0].is_headless);
}

#[test]
fn missing_folder_is_an_empty_list() {
    let scratch = scratch();
    let found = page(&scratch.path().join("nope"));
    assert_eq!(
        (found.recent, found.cursor, found.is_partial),
        (Vec::new(), None, false)
    );
}

#[test]
fn listing_stops_at_its_limits_and_says_so() {
    let scratch = scratch();
    for index in 0..3 {
        let key = format!("{index}1111111-2222-4333-8444-555555555555");
        session(
            scratch.path(),
            &key,
            &[user("a", None, json!("x"))],
            Some(1000 + index),
        );
    }
    let sources = [source(&[scratch.path()])];
    let found = list(&sources, None, None, Instant::now()).unwrap();
    assert_eq!((found.recent.len(), found.is_partial), (1, true));
    let rest = list(&sources, found.cursor.as_deref(), None, later()).unwrap();
    assert_eq!(rest.recent.len(), 2);
    assert!(
        rest.recent
            .iter()
            .all(|entry| entry.chat != found.recent[0].chat)
    );
}

#[test]
fn pages_merge_this_computer_and_linux_newest_first() {
    let scratch = scratch();
    let (one, two) = (scratch.path().join("one"), scratch.path().join("two"));
    fs::create_dir_all(&one).unwrap();
    fs::create_dir_all(&two).unwrap();
    let cwd = |record, cwd: &str| with(record, "cwd", json!(cwd));
    session(
        &one,
        KEY,
        &[cwd(user("a", None, json!("old copy")), "/w/app")],
        Some(100),
    );
    session(
        &two,
        KEY,
        &[cwd(
            user("a", None, json!("new copy")),
            "/w/app/.claude/worktrees/fix",
        )],
        Some(500),
    );
    session(
        &one,
        OTHER,
        &[cwd(user("b", None, json!("other")), "/w/app")],
        Some(300),
    );
    let mut account = source(&[&one, &two]);
    account.rules = Rules::new(vec![Folder::new("/w", "/w")]);
    account.linux_only = vec![LinuxOnly {
        session: "cccccccc-2222-4333-8444-555555555555".to_owned(),
        title: "in linux".to_owned(),
        project: "/home/me/x".to_owned(),
        worktree: None,
        updated_at: jiff::Timestamp::from_second(400).unwrap(),
        is_headless: false,
    }];
    let sources = [account];
    let first = list(&sources, None, Some(2), later()).unwrap();
    assert_eq!(titles(&first.recent), ["new copy", "in linux"]);
    assert_eq!(
        (
            first.recent[0].project.as_str(),
            first.recent[0].worktree.as_deref()
        ),
        ("/w/app", Some("fix"))
    );
    assert!(!first.recent[0].is_linux_only && first.recent[1].is_linux_only);
    let rest = list(&sources, first.cursor.as_deref(), Some(2), later()).unwrap();
    assert_eq!((titles(&rest.recent), rest.cursor), (vec!["other"], None));
    for bad in [
        "",
        "l1.x",
        "l1.1.nope.nope",
        &format!("l1.1.{INSTANCE}.{KEY}.x"),
    ] {
        assert!(matches!(
            list(&sources, Some(bad), None, later()),
            Err(HistoryError::BadCursor)
        ));
    }
    assert!(matches!(
        list(&sources, None, Some(0), later()),
        Err(HistoryError::BadLimit)
    ));
    assert!(matches!(
        list(&sources, None, Some(201), later()),
        Err(HistoryError::BadLimit)
    ));
}
