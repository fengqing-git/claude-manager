//! Pages of a transcript: newest first, older ones by cursor, the same ids whenever they are
//! read, and a file that grows in between.
#![allow(clippy::unwrap_used)]

mod common;

use std::fs;

use cm_chat_proto::limits::{MAX_PAGE_BYTES, encoded_len};
use cm_chat_proto::{ChatItem, ItemBody};
use cm_conversations::history::{History, HistoryError};
use common::*;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn messages(count: usize) -> Vec<Value> {
    (0..count)
        .map(|index| {
            let parent = (index > 0).then(|| format!("u{}", index - 1));
            user(
                &format!("u{index}"),
                parent.as_deref(),
                json!(format!("m{index}")),
            )
        })
        .collect()
}

/// Every page from the newest back, oldest item first.
fn all_pages(history: &mut History, limit: u32) -> (Vec<ChatItem>, usize) {
    let mut items = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let page = history.page(cursor.as_deref(), Some(limit)).unwrap();
        pages += 1;
        assert!(page.items.len() <= limit as usize);
        let mut older = page.items;
        older.extend(items);
        items = older;
        match page.earlier {
            Some(earlier) => cursor = Some(earlier),
            None => return (items, pages),
        }
    }
}

#[test]
fn pages_go_from_the_newest_back_without_gaps_or_repeats() {
    let scratch = scratch();
    write(scratch.path(), &messages(450), b"");
    let mut history = open(scratch.path());
    let first = history.page(None, None).unwrap();
    assert_eq!(first.items.len(), 200);
    assert_eq!(texts(&first.items)[199], "m449");
    let (items, pages) = all_pages(&mut history, 200);
    assert_eq!(pages, 3);
    assert_eq!(items, read(scratch.path()).items);
    assert!(items.windows(2).all(|pair| pair[0].order < pair[1].order));
}

#[test]
fn the_page_before_an_item_is_there_however_far_back_it_is() {
    let scratch = scratch();
    let mut records = messages(300);
    records.push(assistant(
        "a",
        Some("u299"),
        json!([text_block("one"), text_block("two"), text_block("three")]),
    ));
    write(scratch.path(), &records, b"");
    let mut history = open(scratch.path());
    let page = history.page_before("u-u20", Some(10)).unwrap();
    assert_eq!(texts(&page.items)[0], "m10");
    assert_eq!(page.items.len(), 10);
    let before = history.page(page.earlier.as_deref(), Some(20)).unwrap();
    assert_eq!(texts(&before.items)[9], "m9");
    assert_eq!((before.items.len(), before.earlier), (10, None));
    let first = history.page_before("u-u0", None).unwrap();
    assert_eq!((first.items.len(), first.earlier), (0, None));
    // One that shares its record with others has those before it on its page.
    let last = history.page_before("a-a-2", Some(3)).unwrap();
    assert_eq!(texts(&last.items), ["m299", "one", "two"]);
    for missing in ["u-gone", "u", "", &"u".repeat(300)] {
        let page = history.page_before(missing, None);
        assert!(matches!(page, Err(HistoryError::NoItem)), "{missing}");
    }
}

#[test]
fn a_file_that_grows_between_two_pages_goes_on_where_it_was() {
    let scratch = scratch();
    write(scratch.path(), &messages(30), b"");
    let before = read(scratch.path()).items;
    let mut history = open(scratch.path());
    let newest = history.page(None, Some(10)).unwrap();
    let mut more = messages(40);
    more.drain(..30);
    append(scratch.path(), &more);
    let older = history.page(newest.earlier.as_deref(), Some(10)).unwrap();
    assert_eq!(older.items, before[10..20]);
    // The newest page now ends with what was added; what both hold reads the same.
    let now = history.page(None, Some(20)).unwrap();
    assert_eq!(texts(&now.items).last().map(String::as_str), Some("m39"));
    assert_eq!(now.items[..10], newest.items[..]);
    // And a reader that never saw the file before names everything the same way.
    assert_eq!(open(scratch.path()).page(None, Some(20)).unwrap(), now);
}

#[test]
fn a_rewind_written_later_leaves_the_old_line_out_of_the_next_page() {
    let scratch = scratch();
    write(scratch.path(), &messages(6), b"");
    let mut history = open(scratch.path());
    let newest = history.page(None, Some(2)).unwrap();
    assert_eq!(texts(&newest.items), ["m4", "m5"]);
    // Back to m1: m2 to m5 are no longer the conversation.
    append(scratch.path(), &[user("r", Some("u1"), json!("again"))]);
    let older = history.page(newest.earlier.as_deref(), Some(10)).unwrap();
    assert_eq!(texts(&older.items), ["m0", "m1"]);
    assert_eq!(
        texts(&history.page(None, None).unwrap().items),
        ["m0", "m1", "again"]
    );
}

#[test]
fn a_run_of_calls_keeps_one_group_across_pages() {
    let scratch = scratch();
    let mut records = vec![user("u", None, json!("go"))];
    let mut parent = "u".to_owned();
    for index in 0..9 {
        let call = format!("t{index}");
        records.push(assistant(
            &format!("a{index}"),
            Some(&parent),
            json!([tool_use(&call, "Read", json!({}))]),
        ));
        records.push(user(
            &format!("r{index}"),
            Some(&format!("a{index}")),
            json!([tool_result(&call, json!("ok"))]),
        ));
        parent = format!("r{index}");
    }
    records.push(assistant(
        "z",
        Some(&parent),
        json!([text_block("done"), tool_use("x", "Read", json!({}))]),
    ));
    write(scratch.path(), &records, b"");
    let (items, pages) = all_pages(&mut open(scratch.path()), 3);
    assert_eq!(pages, 4);
    let groups: Vec<&str> = calls(&items)
        .iter()
        .map(|call| call.group.as_str())
        .collect();
    assert_eq!(groups, [vec!["t0"; 9], vec!["x"]].concat());
}

#[test]
fn pages_stay_under_the_byte_limit() {
    let scratch = scratch();
    let records: Vec<Value> = (0..40)
        .map(|index| {
            let text = format!("{index}{}", "y".repeat(60 * 1024));
            let parent = (index > 0).then(|| format!("a{}", index - 1));
            assistant(
                &format!("a{index}"),
                parent.as_deref(),
                json!([text_block(&text)]),
            )
        })
        .collect();
    write(scratch.path(), &records, b"");
    let mut history = open(scratch.path());
    let page = history.page(None, None).unwrap();
    assert!(page.items.len() < 40);
    assert!(encoded_len(&page).unwrap() <= MAX_PAGE_BYTES + 1024);
    let (items, _) = all_pages(&mut history, 200);
    assert_eq!(items.len(), 40);
}

#[test]
fn refuses_cursors_and_limits_it_did_not_give() {
    let scratch = scratch();
    write(scratch.path(), &messages(5), b"");
    let mut history = open(scratch.path());
    let earlier = history.page(None, Some(2)).unwrap().earlier.unwrap();
    for bad in [
        "",
        "h1",
        "h1.0.0.0",
        "x.1.2.3",
        &format!("{earlier}.1"),
        "h1.zz.1.1",
    ] {
        assert!(
            matches!(history.page(Some(bad), None), Err(HistoryError::BadCursor)),
            "{bad}"
        );
    }
    for bad in [0, 201] {
        assert!(matches!(
            history.page(None, Some(bad)),
            Err(HistoryError::BadLimit)
        ));
    }
    // Another file in its place: its cursors are not this one's.
    let path = scratch.path().join(format!("{KEY}.jsonl"));
    fs::remove_file(&path).unwrap();
    write(scratch.path(), &messages(8), b"");
    assert!(matches!(
        history.page(Some(&earlier), None),
        Err(HistoryError::BadCursor)
    ));
    assert_eq!(history.page(None, None).unwrap().items.len(), 8);
}

/// An item's whole text, piece by piece.
fn whole(history: &mut History, id: &str) -> String {
    let mut text = String::new();
    let mut offset = 0;
    loop {
        let piece = history.item_text(id, offset).unwrap();
        text.push_str(&piece.text);
        match piece.next {
            Some(next) => offset = next,
            None => return text,
        }
    }
}

#[test]
fn a_long_paste_counts_and_comes_whole_as_it_is_shown() {
    let scratch = scratch();
    let long = "長的紀錄\n".repeat(12_000);
    let long = long.trim();
    let pasted =
        format!("\n\n<pasted_content id=\"d590\">\n{long}\n</pasted_content id=\"d590\">\n");
    let records = [
        user("a", None, json!(format!("why? {pasted}"))),
        user("b", Some("a"), json!(format!("{long} {pasted}"))),
    ];
    write(scratch.path(), &records, b"");
    let mut history = open(scratch.path());
    let items = history.page(None, None).unwrap().items;
    for (item, shown) in items
        .iter()
        .zip([format!("why?\n\n{long}"), long.to_owned()])
    {
        let ItemBody::User {
            text, text_total, ..
        } = &item.body
        else {
            panic!("a message");
        };
        assert!(text.len() <= 64 * 1024 && shown.starts_with(text.as_str()));
        assert_eq!(*text_total, Some(u32::try_from(shown.len()).unwrap()));
        assert!(whole(&mut history, &item.id) == shown, "{}", item.id);
    }
}

#[test]
fn long_texts_come_whole_by_item_text() {
    let scratch = scratch();
    let long = "長".repeat(100 * 1024);
    let output = format!("{}{}", "a".repeat(30_000), "z".repeat(30_000));
    write(
        scratch.path(),
        &[
            assistant(
                "a",
                None,
                json!([
                    text_block(&long),
                    tool_use("t", "Bash", json!({"command": "x"}))
                ]),
            ),
            user("b", Some("a"), json!([tool_result("t", json!(output))])),
        ],
        b"",
    );
    let mut history = open(scratch.path());
    let page = history.page(None, None).unwrap();
    let ItemBody::Assistant {
        text, text_total, ..
    } = &page.items[0].body
    else {
        panic!("a reply");
    };
    assert!(text.len() <= 64 * 1024 && long.starts_with(text.as_str()));
    assert_eq!(*text_total, Some(u32::try_from(long.len()).unwrap()));
    assert_eq!(whole(&mut history, &page.items[0].id), long);
    let call = calls(&page.items)[0];
    assert_eq!(call.output_total, Some(60_000));
    assert!(
        call.output
            .as_deref()
            .is_some_and(|text| text.starts_with('a') && text.ends_with('z'))
    );
    assert_eq!(whole(&mut history, &page.items[1].id), output);
    assert!(matches!(
        history.item_text(&page.items[0].id, 1),
        Err(HistoryError::BadOffset)
    ));
    assert!(matches!(
        history.item_text(&page.items[0].id, u32::MAX),
        Err(HistoryError::BadOffset)
    ));
    for bad in ["a-zz-0", "u@0", "c-nope", "", "a@x-0"] {
        assert!(
            matches!(history.item_text(bad, 0), Err(HistoryError::NoItem)),
            "{bad}"
        );
    }
}

#[test]
fn an_item_reads_alone_as_its_page_holds_it() {
    let scratch = scratch();
    write(
        scratch.path(),
        &[
            assistant(
                "a",
                None,
                json!([
                    text_block("on it"),
                    tool_use("t", "Bash", json!({"command": "ls"}))
                ]),
            ),
            user("b", Some("a"), json!([tool_result("t", json!("a.txt"))])),
        ],
        b"",
    );
    let mut history = open(scratch.path());
    let page = history.page(None, None).unwrap();
    for item in &page.items {
        assert_eq!(&history.item(&item.id).unwrap(), item, "{}", item.id);
    }
    assert!(calls(&page.items)[0].input.is_some());
    for bad in ["a-zz-0", "c-nope", "", &"c".repeat(300)] {
        assert!(
            matches!(history.item(bad), Err(HistoryError::NoItem)),
            "{bad}"
        );
    }
}

#[test]
fn what_was_left_out_is_said_on_the_oldest_page() {
    let scratch = scratch();
    let long = format!(
        "{{\"type\":\"user\",\"x\":\"{}\"}}\n",
        "w".repeat(16 * 1024 * 1024)
    );
    let mut raw = long.into_bytes();
    raw.extend(lines(&messages(3)));
    write(scratch.path(), &[], &raw);
    let mut history = open(scratch.path());
    assert_eq!(history.skipped().long_lines, 1);
    let page = history.page(None, None).unwrap();
    assert_eq!(kinds(&page.items), ["notice", "user", "user", "user"]);
    let ItemBody::Notice { code, params } = &page.items[0].body else {
        panic!("a notice");
    };
    assert_eq!(code, "history_partial");
    assert_eq!(params.get("skippedLines").map(String::as_str), Some("1"));
    // A full oldest page leaves the notice for one more.
    let full = history.page(None, Some(3)).unwrap();
    assert_eq!(kinds(&full.items), ["user", "user", "user"]);
    let last = history.page(full.earlier.as_deref(), Some(3)).unwrap();
    assert_eq!((kinds(&last.items), last.earlier), (vec!["notice"], None));
}

/// On this computer too: what is older than the newest part is read once it is asked for.
#[test]
fn pages_go_on_past_the_newest_part_of_a_long_transcript() {
    let scratch = scratch();
    let mut raw = lines(&messages(3));
    let pad = format!("{{\"pad\":\"{}\"}}\n", "p".repeat(15 * 1024 * 1024));
    for _ in 0..5 {
        raw.extend_from_slice(pad.as_bytes());
    }
    let mut late = messages(5);
    raw.extend(lines(&late.split_off(3)));
    write(scratch.path(), &[], &raw);
    let mut history = open(scratch.path());
    let newest = history.page(None, None).unwrap();
    assert_eq!(texts(&newest.items), ["m3", "m4"]);
    let older = history.page(newest.earlier.as_deref(), None).unwrap();
    assert_eq!(texts(&older.items), ["m0", "m1", "m2"]);
    assert_eq!(older.earlier, None);
    assert_eq!(kinds(&older.items), ["user", "user", "user"]);
    // A reader that starts over finds what the older page showed.
    let id = &older.items[0].id;
    assert_eq!(open(scratch.path()).item_text(id, 0).unwrap().text, "m0");
}

/// Claude Code may name, as the last message before a summary, one it never wrote down.
#[test]
fn the_line_goes_on_before_a_summary_that_names_a_message_nobody_wrote() {
    let scratch = scratch();
    let mark = |uuid: &str, before: &str| {
        json!({"type": "system", "subtype": "compact_boundary", "uuid": uuid,
            "parentUuid": null, "logicalParentUuid": before})
    };
    write(
        scratch.path(),
        &[
            user("a", None, json!("first")),
            user("left", Some("a"), json!("taken back")),
            user("b", Some("a"), json!("second")),
            mark("s", "never-written"),
            user("c", Some("s"), json!("third")),
            mark("t", "c"),
            user("d", Some("t"), json!("fourth")),
        ],
        b"",
    );
    let mut history = open(scratch.path());
    let page = history.page(None, None).unwrap();
    assert_eq!(texts(&page.items), ["first", "second", "third", "fourth"]);
}
