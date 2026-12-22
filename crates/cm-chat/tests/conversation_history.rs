//! Where memory's pages end and Claude Code's record goes on, and what memory a conversation
//! takes: it grows with what it holds and shrinks once the whole texts are let go.

mod support;

use cm_chat::conversation::HistoryBoundary;
use cm_chat_proto::limits::KEPT_ITEMS;
use cm_chat_proto::{ChatItemsQuery, ChatOpened, ItemBody, ItemTextQuery, OpenChat};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, event, text, turn_end, turn_start, user};

fn reference(n: usize) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

fn named(words: &str, n: usize) -> serde_json::Value {
    event(json!({ "kind": "user_ref", "ref": reference(n), "text": words }))
}

fn snapshot_earlier(harness: &mut Harness) -> Option<String> {
    let request = OpenChat {
        chat: harness.conversation.chat().clone(),
        epoch: None,
        after: None,
    };
    match harness
        .conversation
        .open(support::at(harness.now), &request)
        .0
    {
        ChatOpened::Snapshot(snapshot) => snapshot.earlier,
        other => panic!("not a snapshot: {other:?}"),
    }
}

/// Every item memory's pages give, oldest first.
fn all_pages(harness: &Harness) -> Vec<String> {
    let mut cursor = format!("o{}", u64::MAX);
    let mut items = Vec::new();
    loop {
        let page = harness.conversation.items_before(&ChatItemsQuery {
            chat: harness.conversation.chat().clone(),
            cursor: cursor.clone(),
            limit: None,
        });
        let mut ids: Vec<String> = page.items.iter().map(|item| item.id.clone()).collect();
        ids.append(&mut items);
        items = ids;
        match page.earlier {
            Some(earlier) => cursor = earlier,
            None => return items,
        }
    }
}

#[test]
fn starts_a_resumed_conversation_with_the_records_last_page() {
    let mut harness = Harness::started();
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::Latest
    );
    assert_eq!(
        snapshot_earlier(&mut harness),
        None,
        "memory has nothing older"
    );
    harness.line(user("go on"));
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::Latest
    );
    harness.line(named("go on", 1));
    let id = harness.items()[0].id.clone();
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::Before {
            item: id,
            reference: reference(1)
        }
    );
}

#[test]
fn has_no_record_to_page_for_a_new_conversation_that_kept_everything() {
    let mut config = support::config();
    config.is_resumed = false;
    let mut harness = Harness::with(config);
    harness.lines(vec![
        support::ready(),
        support::hello(),
        user("hi"),
        named("hi", 1),
    ]);
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::None
    );
}

/// A restart may have lost word of what was said under the id a conversation starts with.
#[test]
fn has_a_past_once_the_bridge_says_its_id_was_written_under() {
    let mut config = support::config();
    config.is_resumed = false;
    let mut harness = Harness::with(config);
    let mut ready = support::ready();
    ready["claimed"] = json!(true);
    harness.lines(vec![ready, support::hello()]);
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::Latest
    );
}

#[test]
fn pages_memory_only_from_the_oldest_message_the_record_names_once_older_ones_went() {
    let mut harness = Harness::started();
    for index in 0..KEPT_ITEMS + 50 {
        harness.line(user(&format!("m{index}")));
        if index % 10 == 5 {
            harness.line(named(&format!("m{index}"), index));
        }
    }
    let oldest_kept = 50;
    let first_named = (oldest_kept..).find(|index| index % 10 == 5).expect("one");
    let HistoryBoundary::Before {
        item,
        reference: named_as,
    } = harness.conversation.history_boundary()
    else {
        panic!("no boundary");
    };
    assert_eq!(named_as, reference(first_named));
    let pages = all_pages(&harness);
    assert_eq!(pages.first(), Some(&item));
    assert_eq!(pages.len(), KEPT_ITEMS - (first_named - oldest_kept));
    let mut whole = Harness::started();
    for index in 0..KEPT_ITEMS + 10 {
        whole.line(user(&format!("m{index}")));
    }
    assert_eq!(whole.conversation.history_boundary(), HistoryBoundary::None);
    assert_eq!(
        all_pages(&whole).len(),
        KEPT_ITEMS,
        "nothing to page from: memory gives all"
    );
}

fn long_answer(harness: &mut Harness, turn: &str) {
    let piece = "x".repeat(40 * 1024);
    harness.lines(vec![
        turn_start(turn),
        text(turn, "0", &piece),
        text(turn, "0", &piece),
        turn_end(turn, "answer"),
    ]);
}

#[test]
fn takes_more_memory_as_it_holds_more_and_less_once_whole_texts_go() {
    let mut harness = Harness::started();
    let mut last = harness.conversation.approx_bytes();
    for round in 0..6 {
        harness.line(user(&format!("round {round}")));
        let now = harness.conversation.approx_bytes();
        assert!(now > last, "a message: {now} after {last}");
        last = now;
        long_answer(&mut harness, &format!("t{round}"));
        let now = harness.conversation.approx_bytes();
        assert!(
            now > last + 80 * 1024,
            "an answer and its whole text: {now} after {last}"
        );
        last = now;
        harness.send(&format!("k{round}"), "later").ok();
        let now = harness.conversation.approx_bytes();
        assert!(now >= last, "a message on its way: {now} after {last}");
        last = now;
    }
    let whole = harness.conversation.full_text_bytes();
    assert_eq!(whole, 6 * 80 * 1024);
    let freed = harness.conversation.drop_full_texts();
    assert_eq!(freed, whole);
    assert_eq!(harness.conversation.approx_bytes(), last - freed);
    assert_eq!(harness.conversation.full_text_bytes(), 0);
}

#[test]
fn leaves_a_text_it_let_go_to_the_record() {
    let mut harness = Harness::started();
    long_answer(&mut harness, "t");
    let item = harness
        .items()
        .into_iter()
        .find(|item| matches!(item.body, ItemBody::Assistant { .. }))
        .expect("an answer");
    let query = ItemTextQuery {
        chat: harness.conversation.chat().clone(),
        item: item.id.clone(),
        offset: 0,
    };
    assert!(harness.conversation.item_text(&query).is_some());
    harness.conversation.drop_full_texts();
    assert_eq!(harness.conversation.item_text(&query), None);
    harness.lines(vec![
        turn_start("u"),
        text("u", "0", "short"),
        turn_end("u", "answer"),
    ]);
    let short = harness
        .items()
        .into_iter()
        .rfind(|item| matches!(item.body, ItemBody::Assistant { .. }))
        .expect("a short answer");
    let page = harness
        .conversation
        .item_text(&ItemTextQuery {
            item: short.id,
            ..query
        })
        .expect("a text memory holds whole");
    assert_eq!(page.text, "short");
}
