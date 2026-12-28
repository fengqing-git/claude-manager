//! What a conversation shows of a message that went in as a paste. Claude Code tells it with marks
//! of its own around it, and its record names it by the text with them.

mod support;

use cm_chat::conversation::{Config, Observation, PersonMessages};
use cm_chat_proto::{ItemBody, ItemTextQuery, ViewerKind, limits::MAX_USER_ITEM_BYTES};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{enters, filled, free_for_picture};
use support::{Harness, config, event, hello, image, ready, text, turn_end, turn_start, user};

const REFERENCE: &str = "00000000-0000-4000-8000-000000000001";

fn pasted(words: &str) -> String {
    format!("\n\n<pasted_content id=\"d590\">\n{words}\n</pasted_content id=\"d590\">\n")
}

/// The words of the messages the conversation shows.
fn shown(harness: &Harness) -> Vec<String> {
    harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::User { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

/// The row of the message in the record, as the plugin tells of it: its start alone.
fn on_record(words: &str) -> Value {
    let start: String = words.chars().take(200).collect();
    event(json!({ "kind": "user_ref", "ref": REFERENCE, "text": start }))
}

#[test]
fn a_paste_is_shown_without_claude_codes_marks_and_keeps_its_place_in_the_record() {
    let log = "Traceback\n  File \"a.py\"\n\nKeyError";
    let long = "a line of a log\n".repeat(40);
    for (told, words) in [
        (pasted(log), log.to_owned()),
        (format!("why? {}", pasted(log)), format!("why?\n\n{log}")),
        (pasted(long.trim()), long.trim().to_owned()),
        // The very same words once more behind them; any other words are told too.
        (format!("Fix it {}", pasted("Fix it")), "Fix it".to_owned()),
        (
            format!("Fix it {}", pasted("Fix it.")),
            "Fix it\n\nFix it.".to_owned(),
        ),
        (
            "what is <\\pasted_content id=\"d590\">?".to_owned(),
            "what is <\\pasted_content id=\"d590\">?".to_owned(),
        ),
    ] {
        let mut harness = Harness::started();
        harness.lines(vec![user(&told), on_record(&told)]);
        assert_eq!(shown(&harness), [words], "{told}");
        let item = &harness.items()[0];
        assert_eq!(
            harness.conversation.reference_of(&item.id),
            Some(REFERENCE),
            "{told}"
        );
    }
}

#[test]
fn messages_told_with_marks_and_without_get_the_records_ids_in_their_order() {
    let reference = |n: usize| format!("00000000-0000-4000-8000-00000000000{n}");
    let told = [
        "one".to_owned(),
        pasted("one\ntwo\nthree\nfour"),
        format!("one {}", pasted("one")),
        "one".to_owned(),
    ];
    let mut harness = Harness::started();
    harness.lines(told.iter().map(|told| user(told)).collect());
    for (n, told) in told.iter().enumerate() {
        harness.line(event(
            json!({ "kind": "user_ref", "ref": reference(n), "text": told }),
        ));
    }
    let named: Vec<_> = harness
        .items()
        .iter()
        .map(|item| {
            harness
                .conversation
                .reference_of(&item.id)
                .map(str::to_owned)
        })
        .collect();
    assert_eq!(
        named,
        (0..4).map(|n| Some(reference(n))).collect::<Vec<_>>()
    );
}

#[test]
fn a_long_paste_counts_and_comes_whole_as_it_is_shown() {
    let long = "長的紀錄\n".repeat(12_000);
    let long = long.trim();
    let marked = format!("[Image #1] {}", pasted(long));
    for (told, pictures) in [(pasted(long), 0), (marked, 1)] {
        let mut harness = Harness::started();
        if pictures > 0 {
            let action = json!({ "kind": "send", "text": long, "images": ["p"] });
            let pictures = vec![image("p")];
            harness
                .command_from(ViewerKind::Desktop, "k1", action, pictures)
                .ok();
            free_for_picture(&mut harness);
            harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
            harness.screen(Observation::ImageMarkers(1));
            filled(&mut harness, None);
        }
        harness.line(event(
            json!({ "kind": "user", "text": told, "origin": "composer", "images": pictures }),
        ));
        let item = harness.items().pop().expect("a message");
        let ItemBody::User {
            text, text_total, ..
        } = &item.body
        else {
            panic!("a message: {item:?}");
        };
        assert!(text.len() <= MAX_USER_ITEM_BYTES && long.starts_with(text.as_str()));
        assert_eq!(*text_total, Some(long.len() as u32));
        let (mut whole, mut next) = (text.clone(), Some(text.len() as u32));
        while let Some(offset) = next {
            let query = ItemTextQuery {
                chat: harness.conversation.chat().clone(),
                item: item.id.clone(),
                offset,
            };
            let page = harness.conversation.item_text(&query).expect("its text");
            whole.push_str(&page.text);
            next = page.next;
        }
        assert!(whole == long, "whole, and nothing of it twice");
    }
}

/// Short words of several lines are no line of the marked text, and it is no text of theirs.
#[test]
fn short_lines_told_with_marks_are_known_as_read() {
    let words = "1\n2\n3\n4\n5";
    let mut harness = Harness::with(Config {
        person: PersonMessages::AtOnce,
        ..config()
    });
    harness.lines(vec![ready(), hello(), turn_start("t1")]);
    harness.send("k1", words).ok();
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    harness.line(user(&pasted(words)));
    assert_eq!(shown(&harness), Vec::<String>::new(), "not read yet");
    harness.line(event(json!({ "kind": "user_read", "text": pasted(words) })));
    assert_eq!(shown(&harness), [words]);
    harness.lines(vec![text("t1", "b", "Five."), turn_end("t1", "answer")]);
    harness.advance(10_000);
    assert_eq!(enters(&harness), 1, "it does not go in again");
}
