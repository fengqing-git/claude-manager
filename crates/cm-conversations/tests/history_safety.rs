//! What the reader refuses and survives: names that leave the folder, links and pipes, a
//! folder swapped underneath, odd and damaged records, lines longer than a record may be, and
//! a transcript longer than it reads whole.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::os::unix::fs::symlink;

use cm_chat_proto::ItemBody;
use cm_conversations::history::{History, HistoryError, Storage};
use common::*;
use nix::sys::stat::Mode;
use pretty_assertions::assert_eq;
use serde_json::json;

#[test]
fn refuses_anything_but_a_session_id() {
    let scratch = scratch();
    // Claude Code writes them in lower case, which the contract's ids are too.
    let upper = OTHER.to_uppercase();
    let long = "x".repeat(36);
    let climbing = format!("{KEY}/../{KEY}");
    let line = format!("{KEY}\n");
    for bad in [
        "../../../etc/passwd",
        "..",
        "",
        &long,
        &climbing,
        &line,
        &upper,
    ] {
        assert!(
            matches!(
                Storage::new(scratch.path(), bad),
                Err(HistoryError::BadSession)
            ),
            "{bad:?}"
        );
    }
}

#[test]
fn refuses_a_link_where_the_file_should_be() {
    let scratch = scratch();
    let elsewhere = scratch.path().join("elsewhere.jsonl");
    fs::write(&elsewhere, lines(&[user("a", None, json!("not here"))])).unwrap();
    symlink(&elsewhere, scratch.path().join(format!("{KEY}.jsonl"))).unwrap();
    assert!(matches!(
        History::open(storage(scratch.path())),
        Err(HistoryError::Open(_))
    ));
}

#[test]
fn refuses_a_folder_that_is_a_link_or_was_swapped() {
    let scratch = scratch();
    let real = scratch.path().join("real");
    fs::create_dir_all(&real).unwrap();
    write(&real, &[user("a", None, json!("hello"))], b"");
    let linked = scratch.path().join("linked");
    symlink(&real, &linked).unwrap();
    assert!(matches!(
        Storage::new(&linked, KEY),
        Err(HistoryError::Folder(_))
    ));
    let mut history = open(&real);
    fs::rename(&real, scratch.path().join("moved")).unwrap();
    fs::create_dir_all(&real).unwrap();
    write(&real, &[user("a", None, json!("someone else's"))], b"");
    assert!(matches!(
        history.page(None, None),
        Err(HistoryError::Replaced)
    ));
}

#[test]
fn a_pipe_is_no_transcript_and_is_not_waited_on() {
    let scratch = scratch();
    let path = scratch.path().join(format!("{KEY}.jsonl"));
    nix::unistd::mkfifo(&path, Mode::S_IRUSR | Mode::S_IWUSR).unwrap();
    assert!(matches!(
        History::open(storage(scratch.path())),
        Err(HistoryError::Open(_))
    ));
}

#[test]
fn a_failure_says_nothing_of_the_path() {
    let scratch = scratch();
    let error = History::open(storage(scratch.path())).unwrap_err();
    let words = format!(
        "{error}: {}",
        std::error::Error::source(&error)
            .map(ToString::to_string)
            .unwrap_or_default()
    );
    assert!(
        !words.contains(&*scratch.path().to_string_lossy()),
        "{words}"
    );
    assert!(!words.contains(KEY), "{words}");
}

#[test]
fn odd_and_damaged_records_never_stop_the_read() {
    let scratch = scratch();
    let deep = format!("{}1{}", "[".repeat(300), "]".repeat(300));
    let mut raw = Vec::new();
    for line in [
        "\u{feff}{\"type\":\"user\"}",
        "{\"type\":\"user\",\"uuid\":[1],\"message\":{\"content\":\"listed uuid\"}}",
        "{\"type\":\"user\",\"uuid\":\"p\",\"parentUuid\":{\"x\":1},\"message\":{\"content\":7}}",
        "{\"type\":\"assistant\",\"uuid\":\"q\",\"parentUuid\":\"p\",\"message\":{\"id\":{\"x\":1},\"content\":[\"a\",1,null,{\"type\":\"tool_use\"},{\"type\":\"text\",\"text\":5}]}}",
        "{\"type\":\"user\",\"uuid\":\"r\",\"parentUuid\":\"q\",\"message\":{\"content\":[{\"type\":\"tool_result\",\"tool_use_id\":\"nobody\",\"content\":{\"no\":1}}]}}",
        "{\"type\":\"user\",\"uuid\":\"s\",\"parentUuid\":\"r\",\"origin\":{\"kind\":\"task-notification\"},\"message\":{\"content\":\"<status>x</status>\"}}",
        &deep,
        "{\"type\":\"user\",\"uuid\":\"t\",\"parentUuid\":\"s\",\"message\":\"not an object\"}",
        "",
        "   ",
    ] {
        raw.extend_from_slice(line.as_bytes());
        raw.push(b'\n');
    }
    raw.extend_from_slice(b"{\"type\":\"user\",\"text\":\"\xff\xfe\"}\n");
    raw.extend_from_slice(&lines(&[user("u", Some("t"), json!("still read"))]));
    write(scratch.path(), &[], &raw);
    let read = read(scratch.path());
    assert_eq!(texts(&read.items), ["still read"]);
    assert_eq!(read.skipped.unreadable_lines, 3);
    // A message whose uuid is no text has none, so it is not on the conversation's line.
    assert!(!read.skipped.is_partial());
}

#[test]
fn a_line_longer_than_a_record_may_be_is_skipped_and_said() {
    let scratch = scratch();
    let mut raw = lines(&[user("a", None, json!("before"))]);
    raw.extend(
        format!(
            "{{\"type\":\"user\",\"pad\":\"{}\"}}\n",
            "p".repeat(16 * 1024 * 1024)
        )
        .into_bytes(),
    );
    raw.extend(lines(&[user("b", Some("a"), json!("after"))]));
    write(scratch.path(), &[], &raw);
    let read = read(scratch.path());
    assert_eq!(read.skipped.long_lines, 1);
    assert_eq!(kinds(&read.items), ["notice", "user", "user"]);
    assert_eq!(texts(&read.items), ["before", "after"]);
}

#[test]
fn a_transcript_longer_than_it_reads_whole_is_read_from_its_newest_part() {
    let scratch = scratch();
    let mut raw = lines(&[user("a", None, json!("early"))]);
    let pad = format!("{{\"pad\":\"{}\"}}\n", "p".repeat(17 * 1024 * 1024));
    for _ in 0..4 {
        raw.extend_from_slice(pad.as_bytes());
    }
    raw.extend(lines(&[user("b", Some("a"), json!("late"))]));
    write(scratch.path(), &[], &raw);
    let read = read(scratch.path());
    assert_eq!(texts(&read.items), ["late"]);
    assert!(read.skipped.bytes > 0 && read.skipped.bytes < raw.len() as u64);
    assert_eq!(read.skipped.long_lines, 3);
    let ItemBody::Notice { code, .. } = &read.items[0].body else {
        panic!("a notice");
    };
    assert_eq!(code, "history_partial");
}

#[test]
fn a_last_record_without_its_line_break_is_read_once() {
    let scratch = scratch();
    let records = [
        user("a", None, json!("one")),
        user("b", Some("a"), json!("two")),
    ];
    let mut raw = lines(&records);
    raw.pop();
    write(scratch.path(), &[], &raw);
    let mut history = open(scratch.path());
    assert_eq!(
        texts(&history.page(None, None).unwrap().items),
        ["one", "two"]
    );
    let mut rest = b"\n".to_vec();
    rest.extend(lines(&[user("c", Some("b"), json!("three"))]));
    let path = scratch.path().join(format!("{KEY}.jsonl"));
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, &rest).unwrap();
    assert_eq!(
        texts(&history.page(None, None).unwrap().items),
        ["one", "two", "three"]
    );
    // A record that turns out to go on is no record: the file is read anew.
    let mut cut = lines(&records);
    cut.pop();
    fs::write(&path, &cut).unwrap();
    let mut history = open(scratch.path());
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, b" trailing words\n").unwrap();
    assert_eq!(texts(&history.page(None, None).unwrap().items), ["one"]);
}
