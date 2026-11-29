//! What memory keeps of a reply's or thinking's whole text once it let the text go: a print
//! that knows that text again, word for word and as memory cut it, and the person's message it
//! came after, for `chat.itemText` to find it in Claude Code's record.

mod support;

use cm_chat::conversation::{BlockKind, ItemText, LetGo};
use cm_chat_proto::limits::{MAX_ASSISTANT_BYTES, MAX_THINKING_BYTES, cut_bytes};
use cm_chat_proto::{ItemBody, ItemTextQuery};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, event, text, turn_end, turn_start, user};

const REFERENCE: &str = "00000000-0000-4000-8000-000000000042";

fn thinking(turn: &str, block: &str, text: &str) -> serde_json::Value {
    event(json!({ "kind": "thinking", "turn": turn, "block": block, "text": text }))
}

fn query(harness: &Harness, item: &str) -> ItemTextQuery {
    ItemTextQuery {
        chat: harness.conversation.chat().clone(),
        item: item.to_owned(),
        offset: 0,
    }
}

fn let_go(harness: &Harness, item: &str) -> LetGo {
    match harness.conversation.find_item_text(&query(harness, item)) {
        Some(ItemText::InRecord(let_go)) => let_go,
        other => panic!("not let go: {other:?}"),
    }
}

fn total_of(harness: &Harness, item: &str) -> Option<u32> {
    let item = harness.items().into_iter().find(|found| found.id == item)?;
    match item.body {
        ItemBody::Assistant { text_total, .. } | ItemBody::Thinking { text_total, .. } => {
            text_total
        }
        _ => None,
    }
}

#[test]
fn a_reply_and_thinking_it_let_go_are_known_again_by_their_print() {
    let mut harness = Harness::started();
    let thought = "想".repeat(30_000);
    let reply = "回答 ".repeat(20_000);
    harness.lines(vec![
        user("why"),
        event(json!({ "kind": "user_ref", "ref": REFERENCE, "text": "why" })),
        turn_start("t"),
        thinking("t", "0.0", &thought[..45_000]),
        thinking("t", "0.0", &thought[45_000..]),
        text("t", "0.1", &reply),
        turn_end("t", "answer"),
    ]);
    let (reply_id, thought_id) = ("text-t-0.1", "think-t-0.0");
    let whole = harness
        .conversation
        .find_item_text(&query(&harness, reply_id));
    assert!(matches!(whole, Some(ItemText::Page(_))), "{whole:?}");
    let freed = harness.conversation.drop_full_texts();
    let kept_thinking = cut_bytes(&thought, MAX_THINKING_BYTES).len();
    assert_eq!(freed, reply.len() + kept_thinking);

    let found = let_go(&harness, reply_id);
    assert_eq!(found.after.as_deref(), Some(REFERENCE));
    assert_eq!(found.print.kind(), BlockKind::Text);
    assert_eq!(found.print.bytes(), reply.len());
    assert_eq!(found.print.kept(&reply), Some(reply.as_str()));
    assert_eq!(found.print.kept(&reply.replacen('回', "答", 1)), None);
    assert_eq!(
        harness.conversation.item_text(&query(&harness, reply_id)),
        None,
        "the page is the record's to give"
    );
    // Thinking past what memory keeps: the record's is cut where memory cut it.
    let found = let_go(&harness, thought_id);
    let kept = cut_bytes(&thought, MAX_THINKING_BYTES);
    assert_eq!(found.print.kind(), BlockKind::Thinking);
    assert_eq!(found.print.kept(&thought), Some(kept));
    assert_eq!(found.print.kept(kept), Some(kept));
    assert_eq!(total_of(&harness, thought_id), Some(kept.len() as u32));
}

#[test]
fn the_bound_on_whole_texts_lets_the_oldest_go_with_its_print() {
    let mut harness = Harness::started();
    let replies: Vec<String> = (0..5)
        .map(|at| format!("{at}").repeat(MAX_ASSISTANT_BYTES - 1000))
        .collect();
    harness.line(turn_start("t"));
    for (at, reply) in replies.iter().enumerate() {
        // In pieces, as the plugin streams them: one event holds at most 256 Ki units.
        for piece in reply.as_bytes().chunks(200_000) {
            let piece = std::str::from_utf8(piece).unwrap();
            harness.line(text("t", &format!("0.{at}"), piece));
        }
    }
    harness.line(turn_end("t", "answer"));
    let found = let_go(&harness, "text-t-0.0");
    assert_eq!(found.after, None, "no message of the person's before it");
    assert_eq!(found.print.kept(&replies[0]), Some(replies[0].as_str()));
    let kept = harness
        .conversation
        .find_item_text(&query(&harness, "text-t-0.4"));
    assert!(matches!(kept, Some(ItemText::Page(_))), "the newest stay");
}

#[test]
fn a_block_that_goes_on_after_its_text_was_let_go_is_known_whole() {
    let mut harness = Harness::started();
    let start = "a".repeat(70_000);
    harness.lines(vec![
        turn_start("t"),
        text("t", "0", &start),
        thinking("t", "1", "between"),
    ]);
    harness.conversation.drop_full_texts();
    harness.line(text("t", "0", "字 and the rest"));
    harness.line(turn_end("t", "answer"));
    let whole = format!("{start}字 and the rest");
    assert_eq!(total_of(&harness, "text-t-0"), Some(whole.len() as u32));
    let found = let_go(&harness, "text-t-0");
    assert_eq!(found.print.kept(&whole), Some(whole.as_str()));
    assert_eq!(found.print.kept(&start), None);
    let shown = harness
        .items()
        .into_iter()
        .find(|item| item.id == "text-t-0")
        .unwrap();
    let ItemBody::Assistant { text, .. } = shown.body else {
        panic!("a reply");
    };
    assert!(whole.starts_with(&text), "its start as it was");
}

#[test]
fn a_message_it_let_go_is_still_found_by_its_ref() {
    let mut harness = Harness::started();
    let long = "m".repeat(100_000);
    harness.lines(vec![
        user(&long),
        event(json!({ "kind": "user_ref", "ref": REFERENCE, "text": "m" })),
    ]);
    let message = harness
        .items()
        .into_iter()
        .find(|item| matches!(item.body, ItemBody::User { .. }))
        .unwrap();
    harness.conversation.drop_full_texts();
    assert!(
        harness
            .conversation
            .find_item_text(&query(&harness, &message.id))
            .is_none(),
        "the record names it"
    );
}
