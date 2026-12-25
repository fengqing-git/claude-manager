//! What a phone reads of a conversation, each way it reads it, when the chat service behind the
//! remote methods redacted nothing (`testing::leaky`): the remote layer's own check keeps every
//! tool input and output, Bash output, diff, thought, slash command output, task summary,
//! sub-session prompt and tool image on the computer, and gives a permission card's whole input.
//! Each way has a test of its own; `docs/protocol.md` (手機看不到的內容) has the table.

use cm_chat_proto::limits::ITEM_TEXT_PAGE_BYTES;
use cm_chat_proto::{
    CardAsk, ChatCommandResult, ChatEvent, ChatEventBatch, ChatEventBody, ChatItem, ChatOpened,
    ItemBody, PermissionModeId, QueuedMessage, Timestamp,
};
use cm_remote::api::{ApiError, Missing};
use serde_json::{Value, json};

use super::api::{Api, chat_json, command, connected};
use crate::remote::api::shown::attachment_note::NOTE;
use crate::remote::api::{ChatPush, QueuedWhole};
use crate::remote::testing::chats::{chat, live};
use crate::remote::testing::leaky::{self, has_what_a_phone_sees, leaks};

async fn holding() -> Api {
    let api = connected().await;
    api.chats.hold(leaky::items());
    api
}

#[track_caller]
fn shows_only_what_a_phone_may(received: &Value) {
    let text = received.to_string();
    assert_eq!(leaks(&text), Vec::<String>::new(), "{text}");
    assert!(has_what_a_phone_sees(&text), "{text}");
}

#[tokio::test(start_paused = true)]
async fn the_snapshot_a_phone_opens_with() {
    let mut api = holding().await;
    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert_eq!(opened["opened"]["kind"], "snapshot");
    shows_only_what_a_phone_may(&opened);
    // What stays of a tool call is its line.
    let items = opened["opened"]["items"].as_array().unwrap();
    let bash = items.iter().find(|item| item["id"] == "bash").unwrap();
    assert_eq!(bash["body"]["name"], "Bash");
    assert_eq!(bash["body"]["target"], "app.ts");
}

#[tokio::test(start_paused = true)]
async fn the_events_a_phone_opens_with_after_a_gap() {
    let mut api = holding().await;
    let opened = api
        .call(
            "chat.open",
            json!({"chat": chat_json(), "epoch": "e1", "after": 3}),
        )
        .await
        .unwrap();
    assert_eq!(opened["opened"]["kind"], "events");
    shows_only_what_a_phone_may(&opened);
}

#[tokio::test(start_paused = true)]
async fn the_events_a_phone_follows() {
    let mut api = connected().await;
    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let subscription = opened["subscription"].as_u64().unwrap();
    api.chats.push(&ChatPush::Events(ChatEventBatch {
        chat: chat(),
        epoch: "e1".to_owned(),
        events: leaky::events(),
        next: 16,
    }));
    let (to, batch) = api.next_event().await;
    assert_eq!(to, subscription);
    shows_only_what_a_phone_may(&batch);
    let pieces: Vec<(&str, &str)> = batch["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["body"]["kind"] == "textAppended")
        .map(|event| {
            (
                event["body"]["id"].as_str().unwrap(),
                event["body"]["text"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        pieces,
        [
            ("t1", ""),
            ("never-shown", ""),
            ("a1", " And the tests pass.")
        ],
        "only Claude's words it was shown streaming"
    );
}

#[tokio::test(start_paused = true)]
async fn the_events_a_phone_is_given_again_on_its_feed() {
    let mut api = connected().await;
    api.call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    api.chats.push(&ChatPush::Opened(ChatOpened::Events {
        events: leaky::events(),
        next: 16,
        has_later: false,
    }));
    let (_, batch) = api.next_event().await;
    shows_only_what_a_phone_may(&batch);
}

#[tokio::test(start_paused = true)]
async fn the_history_a_phone_pages_back_through() {
    let mut api = holding().await;
    let page = api
        .call("chat.items", json!({"chat": chat_json(), "cursor": "o99"}))
        .await
        .unwrap();
    assert_eq!(
        page["items"].as_array().unwrap().len(),
        leaky::items().len()
    );
    shows_only_what_a_phone_may(&page);
}

#[tokio::test(start_paused = true)]
async fn a_whole_text_a_phone_reads() {
    let mut api = holding().await;
    let not_found = Err(ApiError::NotFound {
        what: Missing::Item,
    });
    // Thinking, what tools gave back, slash commands, task summaries and sub-session prompts,
    // in memory or only in the record, never reach the service.
    for item in [
        "t1",
        "bash",
        "edit",
        "read",
        "fetch",
        "c1",
        "task-result-1",
        "request-2",
        "c-toolu_01",
        "t-1f0e0000-0000-4000-8000-000000000000-0",
        "r-toolu_01",
        "unknown-1",
    ] {
        let asked = api
            .call("chat.itemText", json!({"chat": chat_json(), "item": item}))
            .await;
        assert_eq!(asked, not_found, "{item}");
    }
    assert!(!api.chats.calls().contains(&"itemText"));
    for item in [
        "u1",
        "a1",
        "request-1",
        "u-1f0e0000-0000-4000-8000-000000000000",
    ] {
        let read = api
            .call("chat.itemText", json!({"chat": chat_json(), "item": item}))
            .await;
        assert!(read.is_ok(), "{item}: {read:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn an_image_a_phone_reads() {
    let mut api = holding().await;
    for image in ["read", "toolu_01", "bash-0", "x-img-1"] {
        assert_eq!(
            api.call("chat.image", json!({"chat": chat_json(), "image": image}))
                .await,
            Err(ApiError::NotFound {
                what: Missing::Image
            }),
            "{image}"
        );
    }
    assert!(!api.chats.calls().contains(&"image"));
    // A person's image goes to the service, which finds none here.
    for image in ["img-1", "i-1f0e0000-0000-4000-8000-000000000000-0"] {
        api.call("chat.image", json!({"chat": chat_json(), "image": image}))
            .await
            .unwrap_err();
    }
    assert_eq!(
        api.chats
            .calls()
            .iter()
            .filter(|call| **call == "image")
            .count(),
        2
    );
}

#[tokio::test(start_paused = true)]
async fn a_card_another_viewer_answered_first() {
    let mut api = holding().await;
    let mut state = live(PermissionModeId::Default);
    state.settled = vec!["request-1".to_owned()];
    api.chats.set(chat(), state);
    let mut answered = leaky::items()
        .into_iter()
        .find(|item| item.id == "request-2")
        .unwrap();
    answered.fallback = Some("FALLBACK-ANSWERED-SECRET".to_owned());
    api.chats
        .answer_next(ChatCommandResult::AlreadyAnswered { item: answered });
    let late = api
        .call(
            "chat.command",
            command(
                "a1",
                json!({"kind": "answer", "card": "request-1",
                       "answer": {"kind": "permission", "decision": "allow"}}),
            ),
        )
        .await
        .unwrap();
    assert_eq!(late["outcome"], "alreadyAnswered");
    assert_eq!(leaks(&late.to_string()), Vec::<String>::new(), "{late}");
}

/// What a phone approves is the whole of what a permission card asks, every line of it, in each
/// way it reads the card (S1 of the security review).
#[tokio::test(start_paused = true)]
async fn a_permission_card_reaches_a_phone_whole() {
    let mut api = holding().await;
    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let page = api
        .call("chat.items", json!({"chat": chat_json(), "cursor": "o99"}))
        .await
        .unwrap();
    for received in [&opened["opened"]["items"], &page["items"]] {
        let card = received
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "request-1")
            .unwrap();
        let ask: CardAsk = serde_json::from_value(card["body"]["ask"].clone()).unwrap();
        assert_eq!(ask, leaky::permission_card().ask);
    }
}

/// A message with files as the app sends it, without the note it ends with.
const WITH_A_FILE: &str = "read it\n- /home/u/.cache/cm/attachments/1/a.pdf";

pub(super) fn said(id: &str, text: &str, text_total: Option<u32>) -> ChatItem {
    ChatItem {
        id: id.to_owned(),
        order: 1,
        at: Timestamp::UNIX_EPOCH,
        fallback: None,
        body: ItemBody::User {
            text: text.to_owned(),
            text_total,
            images: Vec::new(),
            from_queue: false,
            is_automatic: false,
            is_report: false,
            reference: None,
        },
    }
}

#[track_caller]
fn has_no_attachment_note(received: &Value) {
    let text = received.to_string();
    assert!(text.contains("a.pdf"), "{text}");
    assert!(!text.contains("attachment-note"), "{text}");
}

/// Every page of an item's text, as a phone follows `next`.
async fn read_whole(api: &mut Api, item: &str) -> String {
    let mut whole = String::new();
    let mut offset = 0;
    loop {
        let query = json!({"chat": chat_json(), "item": item, "offset": offset});
        let page = api.call("chat.itemText", query).await.unwrap();
        whole.push_str(page["text"].as_str().unwrap());
        match page["next"].as_u64() {
            Some(next) => offset = next,
            None => return whole,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_persons_words_come_without_the_attachment_note() {
    let sent = format!("{WITH_A_FILE}{NOTE}");
    let mut api = connected().await;
    // Whole, and one that holds only its start, which stops inside the note.
    api.chats.hold(vec![
        said("u1", &sent, None),
        said("u2", &sent[..WITH_A_FILE.len() + 40], Some(90_000)),
    ]);
    for open in [
        json!({"chat": chat_json()}),
        json!({"chat": chat_json(), "epoch": "e1", "after": 0}),
    ] {
        let opened = api.call("chat.open", open).await.unwrap();
        has_no_attachment_note(&opened);
    }
    let page = api
        .call("chat.items", json!({"chat": chat_json(), "cursor": "o9"}))
        .await
        .unwrap();
    for item in [&page["items"][0], &page["items"][1]] {
        assert_eq!(item["body"]["text"], WITH_A_FILE);
    }

    api.chats.push(&ChatPush::Events(ChatEventBatch {
        chat: chat(),
        epoch: "e1".to_owned(),
        events: vec![ChatEvent {
            seq: 3,
            at: Timestamp::UNIX_EPOCH,
            body: ChatEventBody::QueueChanged {
                queue: vec![QueuedMessage {
                    id: "q1".to_owned(),
                    key: "k1".to_owned(),
                    text: sent.clone(),
                    images: Vec::new(),
                    is_failed: false,
                    stage: None,
                }],
            },
        }],
        next: 4,
    }));
    let (_, batch) = api.next_event().await;
    has_no_attachment_note(&batch);

    let mut state = live(PermissionModeId::Default);
    state.queued = vec![QueuedWhole {
        id: "q1".to_owned(),
        text: sent.clone(),
        images: Vec::new(),
    }];
    api.chats.set(chat(), state);
    api.chats.answer_next(ChatCommandResult::Withdrawn {
        text: sent.clone(),
        images: Vec::new(),
    });
    let take_back = json!({"kind": "unqueue", "entry": "q1", "isBackToBox": true});
    let back = api
        .call("chat.command", command("k2", take_back))
        .await
        .unwrap();
    assert_eq!(back["text"], WITH_A_FILE);

    // Messages sent as one, read whole: the second note lies across the service's first page.
    let words = "x".repeat(ITEM_TEXT_PAGE_BYTES - WITH_A_FILE.len() - NOTE.len() - 102);
    let merged = format!("{WITH_A_FILE}{NOTE}\n\n{words}{NOTE}");
    api.chats.hold_text("u1", merged);
    assert_eq!(
        read_whole(&mut api, "u1").await,
        format!("{WITH_A_FILE}\n\n{words}")
    );
    // One only Claude Code's record holds.
    let recorded = "u-1f0e0000-0000-4000-8000-000000000000";
    api.chats.hold_text(recorded, sent);
    assert_eq!(read_whole(&mut api, recorded).await, WITH_A_FILE);
}
