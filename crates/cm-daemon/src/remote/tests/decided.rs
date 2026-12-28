//! What comes after a decision on a command in the same row of a member's conversation, each way
//! a phone reads it: sent where the record of decisions says where the decision ends, and held
//! back with the command and the note where it does not (`crew::asks::told` finds that end).

use cm_chat_proto::{
    ChatEvent, ChatEventBatch, ChatEventBody, ChatItem, ChatOpened, QueuedMessage, Timestamp,
};
use cm_store::CrewAskRecord;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::api::{Api, chat_json, connected};
use super::shown::said;
use crate::remote::api::ChatPush;
use crate::remote::api::shown::{Sight, Streaming};
use crate::remote::testing::chats::{FakeChats, chat};

const SENTENCE: &str = "[Claude Manager approval] The person approved the command you asked about.";
/// The rest of that decision, as the member is told it.
const HELD_BACK: &str = " Run it once, exactly as you asked it, from the same folder, then go on. \
    This approves nothing else:\ngit commit -m 'one\n\ntwo'\nNote from them:\nsquash it\n\nlater";
const AFTER: &str = "做完就停。\n\n不要合併，# 也 *別* 刪。";

fn row() -> String {
    format!("{SENTENCE}{HELD_BACK}\n\n{AFTER}")
}

fn decided() -> Vec<CrewAskRecord> {
    vec![CrewAskRecord {
        id: "kaaaaa".to_owned(),
        goal: "oaaaaa".to_owned(),
        task: Some("taaaaa".to_owned()),
        kind: "command".to_owned(),
        body: json!({"command": "git commit -m 'one\n\ntwo'", "note": "squash it\n\nlater"})
            .to_string(),
        state: "answered".to_owned(),
        answer: Some("approved".to_owned()),
        answered_by: Some("user".to_owned()),
        created_at: Timestamp::UNIX_EPOCH,
        answered_at: Some(Timestamp::UNIX_EPOCH),
        plugin: None,
    }]
}

/// A phone at a conversation that holds `items`, a member's when `is_members`, with that
/// decision on record.
async fn at(items: Vec<ChatItem>, is_members: bool) -> Api {
    let api = connected().await;
    if is_members {
        api.chats.give_to_crew(chat());
    }
    api.chats.decide(decided());
    api.chats.hold(items);
    api
}

/// Item `u1` as it stands anywhere in what a phone received.
fn found(received: &Value) -> Option<Value> {
    match received {
        Value::Object(fields) if fields.get("id") == Some(&json!("u1")) => Some(received.clone()),
        Value::Object(fields) => fields.values().find_map(found),
        Value::Array(all) => all.iter().find_map(found),
        _ => None,
    }
}

/// The item in each way a phone reads one: a page, a snapshot, the events after a gap, those it
/// follows and those it is given again.
async fn each_way(item: &ChatItem, is_members: bool) -> Vec<(&'static str, Value)> {
    let mut read = Vec::new();
    let mut api = at(vec![item.clone()], is_members).await;
    let page = json!({"chat": chat_json(), "cursor": "o9"});
    read.push(("page", api.call("chat.items", page).await.unwrap()));
    let gap = json!({"chat": chat_json(), "epoch": "e1", "after": 0});
    read.push(("gap", api.call("chat.open", gap).await.unwrap()));
    let mut api = at(vec![item.clone()], is_members).await;
    let anew = json!({"chat": chat_json()});
    read.push(("snapshot", api.call("chat.open", anew).await.unwrap()));
    let event = |body| ChatEvent {
        seq: 3,
        at: Timestamp::UNIX_EPOCH,
        body,
    };
    let batch = |body| {
        ChatPush::Events(ChatEventBatch {
            chat: chat(),
            epoch: "e1".to_owned(),
            events: vec![event(body)],
            next: 4,
        })
    };
    let (added, changed) = (item.clone(), item.clone());
    let again = ChatPush::Opened(ChatOpened::Events {
        events: vec![event(ChatEventBody::ItemAdded { item: item.clone() })],
        next: 4,
        has_later: false,
    });
    for (way, push) in [
        ("added", batch(ChatEventBody::ItemAdded { item: added })),
        (
            "changed",
            batch(ChatEventBody::ItemChanged { item: changed }),
        ),
        ("again", again),
    ] {
        api.chats.push(&push);
        read.push((way, api.next_event().await.1));
    }
    read.into_iter()
        .map(|(way, received)| (way, found(&received).unwrap_or_else(|| panic!("{way}"))))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn what_follows_a_decision_is_sent_each_way_a_phone_reads_it() {
    let mut item = said("u1", &row(), None);
    item.fallback = Some(row());
    for (is_members, shows) in [
        (true, format!("{SENTENCE}\n\n{AFTER}")),
        // Nobody decides a command in any other conversation: there the words are only like it.
        (false, SENTENCE.to_owned()),
    ] {
        for (way, read) in each_way(&item, is_members).await {
            assert_eq!(read["body"]["text"], shows, "{way}");
            let whole = read.to_string();
            assert!(!whole.contains("git commit"), "{way}: {whole}");
            assert!(!whole.contains("squash it"), "{way}: {whole}");
        }
    }
}

/// Of a row cut short nobody knows what the rest is, whatever the part that is there reads like.
#[tokio::test(start_paused = true)]
async fn of_a_row_cut_short_nothing_after_the_decision_is_sent() {
    let item = said("u1", &row(), Some(90_000));
    for (way, read) in each_way(&item, true).await {
        assert_eq!(read["body"]["text"], SENTENCE, "{way}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_whole_text_of_a_row_is_cut_as_the_row_is() {
    let mut api = at(vec![said("u1", &row(), None)], true).await;
    let recorded = "u-1f0e0000-0000-4000-8000-000000000000";
    for (item, shows) in [
        ("u1", format!("{SENTENCE}\n\n{AFTER}")),
        // When it came is not known of one that only the record holds.
        (recorded, SENTENCE.to_owned()),
    ] {
        api.chats.hold_text(item, row());
        let query = json!({"chat": chat_json(), "item": item});
        let read = api.call("chat.itemText", query).await.unwrap();
        assert_eq!(read["text"], shows, "{item}");
    }
}

#[tokio::test(start_paused = true)]
async fn of_a_waiting_message_only_the_decision_is_sent() {
    let mut api = at(Vec::new(), true).await;
    let opened = json!({"chat": chat_json()});
    api.call("chat.open", opened).await.unwrap();
    let waiting = QueuedMessage {
        id: "q1".to_owned(),
        key: "k1".to_owned(),
        text: row(),
        images: Vec::new(),
        is_failed: false,
        stage: None,
    };
    api.chats.push(&ChatPush::Events(ChatEventBatch {
        chat: chat(),
        epoch: "e1".to_owned(),
        events: vec![ChatEvent {
            seq: 3,
            at: Timestamp::UNIX_EPOCH,
            body: ChatEventBody::QueueChanged {
                queue: vec![waiting],
            },
        }],
        next: 4,
    }));
    let (_, batch) = api.next_event().await;
    let queue = &batch["events"][0]["body"]["queue"];
    assert_eq!(queue[0]["text"], SENTENCE, "{batch}");
}

/// A phone may have a conversation open for hours, and the notes in it be long.
#[tokio::test]
async fn what_was_decided_is_not_held_on_to_between_two_rows() {
    let chats = FakeChats::default();
    chats.decide(decided());
    let events = || {
        let body = ChatEventBody::ItemAdded {
            item: said("u1", &row(), None),
        };
        let (seq, at) = (3, Timestamp::UNIX_EPOCH);
        vec![ChatEvent { seq, at, body }]
    };
    let opened = ChatOpened::Events {
        events: events(),
        next: 4,
        has_later: false,
    };
    let batch = ChatEventBatch {
        chat: chat(),
        epoch: "e1".to_owned(),
        events: events(),
        next: 4,
    };
    let mut streaming = Streaming::of(true, Sight::Lines);
    let mut read = Vec::new();
    let opened = streaming.opened_of(&chats, &chat(), opened).await;
    read.push((json!(opened), format!("{streaming:?}")));
    let batch = streaming.batch_of(&chats, &chat(), batch).await;
    read.push((json!(batch), format!("{streaming:?}")));
    for (shown, left) in read {
        let text = &found(&shown).unwrap()["body"]["text"];
        assert_eq!(*text, format!("{SENTENCE}\n\n{AFTER}"));
        assert!(!left.contains("git commit"), "{left}");
    }
}

#[tokio::test(start_paused = true)]
async fn the_record_of_decisions_is_read_only_for_a_row_that_tells_of_one() {
    for (text, is_members, is_read) in [
        (AFTER.to_owned(), true, false),
        (format!("看到「{SENTENCE}」了嗎"), false, false),
        (row(), true, true),
    ] {
        let mut api = at(vec![said("u1", &text, None)], is_members).await;
        api.chats.hold_text("u1", text.clone());
        let page = json!({"chat": chat_json(), "cursor": "o9"});
        api.call("chat.items", page).await.unwrap();
        let opened = json!({"chat": chat_json()});
        api.call("chat.open", opened).await.unwrap();
        let whole = json!({"chat": chat_json(), "item": "u1"});
        api.call("chat.itemText", whole).await.unwrap();
        let calls = api.chats.calls();
        let read = calls.iter().filter(|call| **call == "decidedIn").count();
        assert_eq!(read, if is_read { 3 } else { 0 }, "{text}");
    }
}
