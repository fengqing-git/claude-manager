//! A reply's or thinking's whole text that a live conversation let go of is found again in the
//! record by what memory knew of it: word for word, among records of the same length that are
//! not it, cut as memory cut it, again after the file grew or was written anew; and not at all
//! when no record holds it.
#![allow(clippy::unwrap_used)]

mod common;

use cm_chat::conversation::{BlockKind, TextPrint};
use cm_chat_proto::limits::{MAX_ASSISTANT_BYTES, MAX_THINKING_BYTES, cut_bytes};
use cm_conversations::history::HistoryError;
use common::*;
use serde_json::{Value, json};

/// `length` bytes that differ from every other `seed`'s.
fn words(seed: u64, length: usize) -> String {
    let mut state = seed | 1;
    let mut text = String::with_capacity(length);
    while text.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        text.push(match state % 6 {
            0 => '字',
            1 => '\n',
            2 => '"',
            _ => char::from(b'a' + (state % 26) as u8),
        });
    }
    while text.len() > length {
        text.pop();
    }
    text
}

fn thinking(text: &str) -> Value {
    json!({"type": "thinking", "thinking": text, "signature": "s"})
}

#[test]
fn finds_a_reply_word_for_word_among_others_as_long() {
    let scratch = scratch();
    let reply = words(1, 100_000);
    let at = (50_000..)
        .find(|&at| reply.as_bytes()[at].is_ascii_lowercase())
        .unwrap();
    let mut decoy = reply.clone();
    decoy.replace_range(at..=at, if &reply[at..=at] == "x" { "y" } else { "x" });
    assert_eq!(decoy.len(), reply.len());
    write(
        scratch.path(),
        &[
            user("u1", None, json!("one")),
            assistant("a1", Some("u1"), json!([text_block(&decoy)])),
            user("u2", Some("a1"), json!("two")),
            assistant("a2", Some("u2"), json!([text_block(&reply)])),
            assistant("a3", Some("a2"), json!([text_block(&decoy)])),
        ],
        b"",
    );
    let print = TextPrint::new(BlockKind::Text, &reply);
    for after in [None, Some("u1"), Some("u2"), Some("nobody")] {
        let mut history = open(scratch.path());
        assert_eq!(
            history.let_go_text("text-t2", &print, after).unwrap(),
            reply,
            "{after:?}"
        );
    }
}

#[test]
fn thinking_is_cut_as_memory_cut_it() {
    let scratch = scratch();
    let long = words(2, MAX_THINKING_BYTES + 5_000);
    write(
        scratch.path(),
        &[
            user("u1", None, json!("think")),
            assistant("a1", Some("u1"), json!([thinking(&long), text_block("ok")])),
        ],
        b"",
    );
    let kept = cut_bytes(&long, MAX_THINKING_BYTES);
    let mut history = open(scratch.path());
    let print = TextPrint::new(BlockKind::Thinking, &long);
    assert_eq!(
        history.let_go_text("think-t1", &print, Some("u1")).unwrap(),
        kept
    );
    // The same words as a reply are not the thinking's, nor the other way round.
    let as_reply = TextPrint::new(BlockKind::Text, &long);
    assert!(matches!(
        history.let_go_text("text-t1", &as_reply, None),
        Err(HistoryError::NoText)
    ));
}

#[test]
fn a_reply_past_what_memory_keeps_is_its_start() {
    let scratch = scratch();
    let long = words(3, MAX_ASSISTANT_BYTES + 10);
    write(
        scratch.path(),
        &[assistant("a1", None, json!([text_block(&long)]))],
        b"",
    );
    let print = TextPrint::new(BlockKind::Text, &long);
    let found = open(scratch.path())
        .let_go_text("text-t1", &print, None)
        .unwrap();
    assert_eq!(found, cut_bytes(&long, MAX_ASSISTANT_BYTES));
}

#[test]
fn a_text_no_assistant_record_holds_is_not_found() {
    let scratch = scratch();
    let reply = words(4, 70_000);
    let shorter = &reply[..reply.char_indices().last().unwrap().0];
    write(
        scratch.path(),
        &[
            user("u1", None, json!(reply.clone())),
            user(
                "u2",
                Some("u1"),
                json!([tool_result("c1", json!(reply.clone()))]),
            ),
            assistant(
                "a1",
                Some("u2"),
                json!([tool_use("c2", "Write", json!({"content": reply.clone()}))]),
            ),
            assistant("a2", Some("a1"), json!([text_block(shorter)])),
        ],
        b"",
    );
    let print = TextPrint::new(BlockKind::Text, &reply);
    let mut history = open(scratch.path());
    assert!(matches!(
        history.let_go_text("text-t1", &print, None),
        Err(HistoryError::NoText)
    ));
}

/// The longest search: no message to start from, and the text the oldest of many records as
/// long. For the figures: `cargo test -p cm-conversations --test history_let_go -- --nocapture`
/// (a debug build; a release one reads faster).
#[test]
fn a_mebibyte_reply_behind_twenty_as_long_is_found_in_good_time() {
    let scratch = scratch();
    let reply = words(7, 1024 * 1024);
    let mut records = vec![
        user("u1", None, json!("long")),
        assistant("a1", Some("u1"), json!([text_block(&reply)])),
    ];
    for at in 0..20 {
        let input = json!({"file_path": "/a", "content": words(100 + at, 1024 * 1024)});
        records.push(assistant(
            &format!("w{at}"),
            Some("a1"),
            json!([tool_use(&format!("c{at}"), "Write", input)]),
        ));
    }
    write(scratch.path(), &records, b"");
    let print = TextPrint::new(BlockKind::Text, &reply);
    let at = std::time::Instant::now();
    let mut history = open(scratch.path());
    let opened = at.elapsed();
    let found = history.let_go_text("k", &print, None).unwrap();
    let searched = at.elapsed() - opened;
    let at = std::time::Instant::now();
    let again = history.let_go_text("k", &print, None).unwrap();
    let remembered = at.elapsed();
    eprintln!(
        "a 1 MiB reply behind 20 MiB of records as long: indexed in {:.0} ms, found in {:.0} ms \
         without a message to start from, read again in {:.1} ms; the index takes {} KiB",
        opened.as_secs_f64() * 1000.0,
        searched.as_secs_f64() * 1000.0,
        remembered.as_secs_f64() * 1000.0,
        history.approx_bytes() / 1024,
    );
    assert_eq!(found, reply);
    assert_eq!(again, reply);
    assert!(remembered < searched, "the place is remembered");
}

#[test]
fn a_place_found_once_holds_while_the_file_grows_and_is_looked_for_again_once_rewritten() {
    let scratch = scratch();
    let reply = words(5, 80_000);
    let records = [
        user("u1", None, json!("one")),
        assistant("a1", Some("u1"), json!([text_block(&reply)])),
    ];
    write(scratch.path(), &records, b"");
    let print = TextPrint::new(BlockKind::Text, &reply);
    let mut history = open(scratch.path());
    assert_eq!(history.let_go_text("k", &print, None).unwrap(), reply);
    append(
        scratch.path(),
        &[assistant(
            "a2",
            Some("a1"),
            json!([text_block(&words(6, 80_000))]),
        )],
    );
    assert_eq!(history.let_go_text("k", &print, None).unwrap(), reply);
    // Written anew with something before it: the place moved, and is found again.
    let mut moved = vec![user("u0", None, json!("zero"))];
    moved.extend(records);
    write(scratch.path(), &moved, b"");
    assert_eq!(history.let_go_text("k", &print, None).unwrap(), reply);
    assert!(history.approx_bytes() > 0);
}
