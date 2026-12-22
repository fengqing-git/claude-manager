//! A transcript that is only in an account's Linux: read piece by piece, its newest part first,
//! it shows what the same file shows on this computer.
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

use cm_chat_proto::ChatItem;
use cm_conversations::history::{Ask, FarError, History, HistoryError};
use common::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const MIB: u64 = 1024 * 1024;

fn message(index: usize, pad: usize) -> Value {
    let parent = (index > 0).then(|| format!("u{}", index - 1));
    let record = user(
        &format!("u{index}"),
        parent.as_deref(),
        json!(format!("m{index}")),
    );
    let record = with(record, "timestamp", json!("2026-11-17T08:00:00.000Z"));
    with(record, "pad", json!("p".repeat(pad)))
}

fn messages(range: std::ops::Range<usize>, pad: usize) -> Vec<u8> {
    let records: Vec<Value> = range.map(|index| message(index, pad)).collect();
    lines(&records)
}

/// A record played in memory: what the script answers, and how much it was asked for.
#[derive(Clone, Default)]
struct Linux {
    record: Arc<Mutex<(u64, Option<Vec<u8>>)>>,
    sent: Arc<Mutex<Vec<u64>>>,
}

impl Linux {
    fn with(bytes: Vec<u8>) -> Self {
        let linux = Self::default();
        linux.put(bytes);
        linux
    }

    /// Another file in its place.
    fn put(&self, bytes: Vec<u8>) {
        let mut record = self.record.lock().unwrap();
        *record = (record.0 + 1, Some(bytes));
    }

    fn append(&self, bytes: &[u8]) {
        let mut record = self.record.lock().unwrap();
        record.1.as_mut().unwrap().extend_from_slice(bytes);
    }

    fn ask(&self) -> Ask {
        let linux = self.clone();
        Box::new(move |argv, limit| {
            let record = linux.record.lock().unwrap();
            let Some(bytes) = &record.1 else {
                return Ok(b"{\"bytes\": null}\n".to_vec());
            };
            let len = bytes.len() as i64;
            let from: i64 = argv[5].parse().unwrap();
            let length: i64 = argv[6].parse().unwrap();
            let from = if from < 0 { len + from } else { from }.clamp(0, len);
            let piece = &bytes[from as usize..(from + length).min(len) as usize];
            let head = json!({"device": 1, "inode": record.0, "bytes": len, "modified": 5,
                "from": from, "length": piece.len()});
            let mut output = format!("{head}\n").into_bytes();
            output.extend_from_slice(piece);
            assert!(output.len() <= limit);
            linux.sent.lock().unwrap().push(piece.len() as u64);
            Ok(output)
        })
    }

    fn open(&self) -> History {
        History::open_in_linux(KEY, self.ask()).unwrap()
    }

    fn sent(&self) -> u64 {
        self.sent.lock().unwrap().iter().sum()
    }
}

/// Every page from the newest back, oldest item first.
fn all(history: &mut History) -> Vec<ChatItem> {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..1000 {
        let page = history.page(cursor.as_deref(), None).unwrap();
        items.splice(0..0, page.items);
        cursor = page.earlier;
        if cursor.is_none() {
            return items;
        }
    }
    panic!("the pages never end");
}

fn numbered(range: std::ops::Range<usize>) -> Vec<String> {
    range.map(|index| format!("m{index}")).collect()
}

/// Asks with the script itself, in a Linux whose home is `home`.
fn script(home: PathBuf) -> Ask {
    Box::new(move |argv, _| {
        let output = Command::new(&argv[0])
            .args(&argv[1..])
            .env("HOME", &home)
            .env("CLAUDE_CONFIG_DIR", home.join("own [place]"))
            .stdin(Stdio::null())
            .output()
            .map_err(|_| FarError::NoAnswer)?;
        Ok(output.stdout)
    })
}

fn has_python() -> bool {
    Command::new("python3")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

fn project_in(home: &Path) -> PathBuf {
    let project = home.join(".claude/projects/-work");
    fs::create_dir_all(&project).unwrap();
    project
}

#[test]
fn the_script_answers_what_a_file_here_shows() {
    if !has_python() {
        eprintln!("skipped: no python3");
        return;
    }
    let home = scratch();
    let project = project_in(home.path());
    assert!(matches!(
        History::open_in_linux(KEY, script(home.path().to_owned())),
        Err(HistoryError::Far(FarError::NoRecord))
    ));
    fs::write(project.join(format!("{KEY}.jsonl")), messages(0..450, 9)).unwrap();
    // An older copy of it in another project is not the one that goes on.
    let other = home.path().join(".claude/projects/-other");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join(format!("{KEY}.jsonl")), messages(0..3, 9)).unwrap();
    let mut far = History::open_in_linux(KEY, script(home.path().to_owned())).unwrap();
    let mut here = open(&project);
    assert_eq!(all(&mut far), all(&mut here));
    assert_eq!(texts(&all(&mut far)), numbered(0..450));
    assert_eq!(far.title(), here.title());
    assert!(far.updated_at() > jiff::Timestamp::UNIX_EPOCH);
    append(&project, &[message(450, 9)]);
    let newest = far.page(None, Some(2)).unwrap();
    assert_eq!(texts(&newest.items), ["m449", "m450"]);
}

#[test]
fn the_script_finds_a_record_where_the_person_keeps_theirs() {
    if !has_python() {
        eprintln!("skipped: no python3");
        return;
    }
    let home = scratch();
    let project = home.path().join("own [place]/projects/-work");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join(format!("{KEY}.jsonl")), messages(0..3, 0)).unwrap();
    let mut far = History::open_in_linux(KEY, script(home.path().to_owned())).unwrap();
    assert_eq!(texts(&all(&mut far)), numbered(0..3));
}

#[cfg(unix)]
#[test]
fn the_script_reads_through_no_link() {
    if !has_python() {
        eprintln!("skipped: no python3");
        return;
    }
    let home = scratch();
    let project = project_in(home.path());
    let elsewhere = home.path().join("elsewhere.jsonl");
    fs::write(&elsewhere, messages(0..3, 0)).unwrap();
    std::os::unix::fs::symlink(&elsewhere, project.join(format!("{KEY}.jsonl"))).unwrap();
    assert!(matches!(
        History::open_in_linux(KEY, script(home.path().to_owned())),
        Err(HistoryError::Far(FarError::NoRecord))
    ));
}

#[test]
fn a_long_record_comes_from_its_newest_part_back_and_whole() {
    const COUNT: usize = 6_000;
    let record = messages(0..COUNT, 6_000);
    let len = record.len() as u64;
    assert!(len > 32 * MIB);
    let linux = Linux::with(record);
    let mut history = linux.open();
    let newest = history.page(None, None).unwrap();
    assert_eq!(texts(&newest.items), numbered(COUNT - 200..COUNT));
    assert!(linux.sent() <= 4 * MIB, "{}", linux.sent());
    assert_eq!(history.title(), None, "its first message was not read");
    let whole = all(&mut history);
    assert_eq!(texts(&whole), numbered(0..COUNT), "no gap, none twice");
    assert_eq!(
        whole[COUNT - 200..],
        newest.items[..],
        "the same every time"
    );
    let again = linux.sent() - len;
    assert!(again <= 1024, "each byte once but its last: {again}");
    assert!(
        linux
            .sent
            .lock()
            .unwrap()
            .iter()
            .all(|sent| *sent <= 16 * MIB)
    );
    assert_eq!(history.title().as_deref(), Some("m0"));
}

#[test]
fn a_cursor_is_good_for_a_reader_that_has_not_read_so_far_back() {
    let linux = Linux::with(messages(0..3_000, 6_000));
    let mut first = linux.open();
    let mut cursor = None;
    for _ in 0..10 {
        cursor = first.page(cursor.as_deref(), None).unwrap().earlier;
    }
    let page = linux.open().page(cursor.as_deref(), None).unwrap();
    let whole = first.page(cursor.as_deref(), None).unwrap();
    assert!(!page.items.is_empty() && whole.items.ends_with(&page.items));
    let oldest = &page.items[..1];
    let text = linux.open().item_text(&oldest[0].id, 0).unwrap().text;
    assert_eq!(vec![text], texts(oldest));
}

#[test]
fn what_it_gained_comes_with_its_newest_page() {
    let mut record = messages(0..5, 0);
    let half = messages(5..6, 0);
    record.extend_from_slice(&half[..20]);
    let linux = Linux::with(record);
    let mut history = linux.open();
    let before = history.page(None, None).unwrap();
    assert_eq!(texts(&before.items), numbered(0..5));
    linux.append(&half[20..]);
    linux.append(&messages(6..8, 0));
    assert_eq!(history.item_text("u-u7", 0).unwrap().text, "m7");
    let after = history.page(None, None).unwrap();
    assert_eq!(texts(&after.items), numbered(0..8));
    // Grown by far more than one piece meanwhile: its newest part is read afresh.
    linux.append(&messages(8..4_000, 6_000));
    let last = history.page(None, Some(3)).unwrap();
    assert_eq!(texts(&last.items), numbered(3_997..4_000));
}

#[test]
fn another_record_in_its_place_is_read_anew() {
    let linux = Linux::with(messages(0..300, 0));
    let mut history = linux.open();
    let earlier = history.page(None, Some(10)).unwrap().earlier.unwrap();
    linux.put(messages(0..4, 0));
    assert_eq!(texts(&all(&mut history)), numbered(0..4));
    assert!(matches!(
        history.page(Some(&earlier), None),
        Err(HistoryError::BadCursor)
    ));
}

/// Claude Code takes back what it wrote of a reply it starts over, then writes on.
#[test]
fn a_record_whose_end_was_taken_back_is_read_anew() {
    let linux = Linux::with(messages(0..5, 0));
    let mut history = linux.open();
    assert_eq!(texts(&all(&mut history)), numbered(0..5));
    let instead = [("x4", "u3", "instead"), ("x5", "x4", "and on")].map(|(uuid, parent, text)| {
        let record = user(uuid, Some(parent), json!(text));
        with(record, "timestamp", json!("2026-11-17T08:00:00.000Z"))
    });
    let mut record = messages(0..4, 0);
    record.extend_from_slice(&lines(&instead));
    assert!(
        record.len() > messages(0..5, 0).len(),
        "no shorter than before"
    );
    linux.record.lock().unwrap().1 = Some(record);
    let shown = texts(&all(&mut history));
    assert_eq!(shown, ["m0", "m1", "m2", "m3", "instead", "and on"]);
}

#[test]
fn a_run_of_calls_the_newest_part_cuts_comes_whole() {
    let mut records = vec![message(0, 0)];
    let mut parent = "u0".to_owned();
    // Sixty replies follow the last call: the newest part has them and a few calls.
    for index in 0..160 {
        let uuid = format!("a{index}");
        let block = if index < 100 {
            tool_use(&format!("c{index}"), "Read", json!({"file_path": "a"}))
        } else {
            text_block(&format!("r{index}"))
        };
        let record = assistant(&uuid, Some(&parent), json!([block]));
        records.push(with(record, "pad", json!("p".repeat(60_000))));
        parent = uuid;
    }
    let linux = Linux::with(lines(&records));
    let mut history = linux.open();
    let newest = history.page(None, None).unwrap();
    assert_eq!((newest.items.len(), calls(&newest.items).len()), (60, 0));
    let items = all(&mut history);
    let groups: std::collections::BTreeSet<&str> = calls(&items)
        .iter()
        .map(|call| call.group.as_str())
        .collect();
    assert_eq!(calls(&items).len(), 100);
    assert_eq!(groups.into_iter().collect::<Vec<_>>(), ["c0"]);
}

#[test]
fn linux_that_cannot_be_asked_is_said_and_asked_again() {
    let linux = Linux::with(messages(0..3, 0));
    let mut inner = linux.ask();
    let is_up = Arc::new(Mutex::new(true));
    let state = Arc::clone(&is_up);
    let ask: Ask = Box::new(move |argv, limit| {
        if !*state.lock().unwrap() {
            return Err(FarError::NotRunning);
        }
        inner(argv, limit)
    });
    let mut history = History::open_in_linux(KEY, ask).unwrap();
    assert_eq!(history.page(None, None).unwrap().items.len(), 3);
    *is_up.lock().unwrap() = false;
    assert!(matches!(
        history.page(None, None),
        Err(HistoryError::Far(FarError::NotRunning))
    ));
    *is_up.lock().unwrap() = true;
    assert_eq!(history.page(None, None).unwrap().items.len(), 3);
    for bad in ["", "../x", "11111111-2222-4333-8444-55555555555G"] {
        assert!(matches!(
            History::open_in_linux(bad, linux.ask()),
            Err(HistoryError::BadSession)
        ));
    }
}
