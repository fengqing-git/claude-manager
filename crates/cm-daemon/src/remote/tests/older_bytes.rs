//! What a phone that declared nothing beyond the first version receives of a conversation, each
//! way it reads it, byte for byte as before the second contract version: `older_bytes.json` was
//! recorded at 349ae2309, with a chat service behind the remote methods that redacted nothing
//! (`testing::leaky`). A body longer than a few lines is kept as its length and SHA-256.

use std::collections::BTreeMap;

use cm_chat_proto::{ChatCommandResult, ChatEventBatch, PermissionModeId};
use cm_remote::{Message, Received};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::api::{Api, chat_json, command, connected};
use crate::remote::api::ChatPush;
use crate::remote::testing::chats::{chat, live};
use crate::remote::testing::leaky;

const RECORDED: &str = include_str!("older_bytes.json");

fn kept(body: &[u8]) -> Value {
    match std::str::from_utf8(body) {
        Ok(text) if text.len() <= 2048 => Value::String(text.to_owned()),
        _ => {
            let digest: String = Sha256::digest(body)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            json!({ "bytes": body.len(), "sha256": digest })
        }
    }
}

/// The body of the answer to `method`, as the phone read it; an error as it read that.
async fn answer(api: &mut Api, method: &str, body: Value) -> Value {
    api.answer_pings().await;
    let response = api
        .harness
        .call(&mut api.conn, &mut api.phone, method, &body.to_string())
        .await;
    match response.result {
        Ok(body) => kept(&body),
        Err(error) => json!({ "error": format!("{error:?}") }),
    }
}

/// The body of the next event, as the phone read it.
async fn event(api: &mut Api) -> Value {
    loop {
        let (_, payload) = api.conn.next_data().await;
        if let Some(Received::Message(Message::Event(event))) = api.phone.receive(&payload) {
            return kept(&event.body);
        }
    }
}

async fn reads() -> BTreeMap<String, Value> {
    let mut api = connected().await;
    api.chats.hold(leaky::items());
    let mut read = BTreeMap::new();
    let open = json!({"chat": chat_json()});
    read.insert("open".to_owned(), answer(&mut api, "chat.open", open).await);
    api.chats.push(&ChatPush::Events(ChatEventBatch {
        chat: chat(),
        epoch: "e1".to_owned(),
        events: leaky::events(),
        next: 16,
    }));
    read.insert("events".to_owned(), event(&mut api).await);
    let gap = json!({"chat": chat_json(), "epoch": "e1", "after": 3});
    read.insert("gap".to_owned(), answer(&mut api, "chat.open", gap).await);
    let page = json!({"chat": chat_json(), "cursor": "o99"});
    read.insert(
        "items".to_owned(),
        answer(&mut api, "chat.items", page).await,
    );
    let mut ids: Vec<String> = leaky::items().into_iter().map(|item| item.id).collect();
    ids.extend(
        [
            "c-toolu_01",
            "t-1-0",
            "t@40-0",
            "r-toolu_01",
            "u-1",
            "a@40-1",
            "unknown-1",
        ]
        .map(str::to_owned),
    );
    for id in ids {
        let query = json!({"chat": chat_json(), "item": id});
        let text = answer(&mut api, "chat.itemText", query).await;
        read.insert(format!("itemText {id}"), text);
        let query = json!({"chat": chat_json(), "image": format!("tool:0:{id}")});
        let image = answer(&mut api, "chat.image", query).await;
        read.insert(format!("image tool:0:{id}"), image);
    }
    for id in ["read", "img-1", "toolu_01"] {
        let query = json!({"chat": chat_json(), "image": id});
        read.insert(
            format!("image {id}"),
            answer(&mut api, "chat.image", query).await,
        );
    }
    let mut state = live(PermissionModeId::Default);
    state.settled = vec!["request-1".to_owned()];
    api.chats.set(chat(), state);
    for (key, id) in [("k1", "request-2"), ("k2", "bash"), ("k3", "t1")] {
        let held = leaky::items().into_iter().find(|item| item.id == id);
        api.chats.answer_next(ChatCommandResult::AlreadyAnswered {
            item: held.unwrap(),
        });
        let answering = json!({"kind": "answer", "card": "request-1",
                               "answer": {"kind": "permission", "decision": "allow"}});
        let answered = answer(&mut api, "chat.command", command(key, answering)).await;
        read.insert(format!("answered {id}"), answered);
    }
    read
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_declared_nothing_new_receives_every_byte_as_before() {
    let read = serde_json::to_value(reads().await).unwrap();
    let recorded: Value = serde_json::from_str(RECORDED).unwrap_or_default();
    if read != recorded {
        let actual = std::env::temp_dir().join("older_bytes.actual.json");
        std::fs::write(&actual, serde_json::to_string_pretty(&read).unwrap()).unwrap();
        panic!(
            "differs from what was recorded; what it read: {}",
            actual.display()
        );
    }
}
