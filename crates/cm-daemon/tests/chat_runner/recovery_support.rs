//! What the rebuild tests share (`recovery_served.rs`, `recovery_load.rs`): a conversation
//! running in `SESSION` with a tab watching it, and waits for what a rebuild shows its viewer,
//! its host and its bridge.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::{ChatWatch, ChatWatchItem};
use cm_daemon::testing::RebuildTiming;
use cm_proto::chat::{
    AddChatImage, ChatCommandResult, ChatListQuery, ChatOpened, ChatRef, ChatSnapshot, ChatStarted,
    ItemBody,
};
use cm_proto::{
    ChatHost, ChatRecoveryCause, ChatRecoveryState, ChatSendQuery, ChatSendState, ViewerPlace,
    method,
};
use serde_json::{Value, json};

use crate::served::{Served, eventually, has, next, until};
use crate::support::{SESSION, event, file_until, parse_lines};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";
pub const QUICK: RebuildTiming = RebuildTiming {
    first_delay: Duration::from_millis(50),
    max_rebuilds: 3,
    window: Duration::from_secs(300),
};

/// A conversation taken up in `SESSION`, its `claude` said `hello`, a tab watching it.
pub struct Running {
    pub host: String,
    pub chat: ChatRef,
    pub tab: ChatWatch,
    pub epoch: String,
}

pub async fn running(served: &Served, run: u32) -> Running {
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = served.start_chat(resume).await;
    let ChatStarted { chat, .. } = started;
    served.hello(&host, run, SESSION).await;
    let mut tab = served.watch(&chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a new viewer gets a snapshot");
    };
    Running {
        host,
        chat,
        tab,
        epoch: snapshot.epoch,
    }
}

pub fn is_ended(event: &Value) -> bool {
    event["kind"] == "ended"
}

/// The stream goes on with a snapshot of a log other than `epoch`'s; what came before it.
pub async fn rebuilt(tab: &mut ChatWatch, epoch: &str) -> (Vec<ChatWatchItem>, Box<ChatSnapshot>) {
    let items = until(tab, |item| {
        matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) if snapshot.epoch != epoch)
    })
    .await;
    let Some(ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot))) = items.last().cloned() else {
        unreachable!("until stops at it");
    };
    assert!(
        !items.iter().any(|item| has(item, is_ended)),
        "the conversation never ended for its viewer"
    );
    (items, snapshot)
}

/// The codes of the notices it holds.
pub fn notices(snapshot: &ChatSnapshot) -> Vec<String> {
    let items = snapshot.items.iter();
    items
        .filter_map(|item| match &item.body {
            ItemBody::Notice { code, .. } => Some(code.clone()),
            _ => None,
        })
        .collect()
}

pub async fn host_of(served: &Served, id: &str) -> ChatHost {
    served
        .run
        .hosts()
        .await
        .into_iter()
        .find(|host| host.id == id)
        .unwrap()
}

/// Waits until the host's rebuild is in `state` for `cause`.
pub async fn until_recovery(
    served: &Served,
    id: &str,
    state: ChatRecoveryState,
    cause: ChatRecoveryCause,
) {
    eventually(|| async {
        host_of(served, id)
            .await
            .recovery
            .is_some_and(|recovery| recovery.state == state && recovery.cause == cause)
    })
    .await;
}

/// Waits for the `run`th Claude Code, which resumes `SESSION`, and plays its `hello` as the
/// `count`th one the host's bridges heard of.
pub async fn hello_again(served: &Served, host: &str, run: u32, count: usize) {
    let args = file_until(
        &served.run.ctl_file(&format!("claude-{run}.args")),
        |bytes| !bytes.is_empty(),
    )
    .await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    assert!(
        args.ends_with(&["--resume".into(), SESSION.into()]),
        "the same session, taken up: {args:?}"
    );
    served.run.say(host, &[crate::support::hello(SESSION)]);
    let modes = |bytes: &[u8]| {
        parse_lines(bytes)
            .iter()
            .filter(|command| command["type"] == "read_modes")
            .count()
    };
    file_until(&served.run.bridge(host).join("commands.jsonl"), |bytes| {
        modes(bytes) >= count
    })
    .await;
    eventually(|| async { host_of(served, host).await.recovery.is_none() }).await;
}

pub fn queue_keys(queue: &Value) -> Vec<String> {
    queue
        .as_array()
        .map(|queue| {
            queue
                .iter()
                .map(|entry| entry["key"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// The queue the tab knows after `snapshot`: its own, or a later `queueChanged`'s.
pub async fn queue_after(tab: &mut ChatWatch, snapshot: &ChatSnapshot, wanted: &[&str]) {
    let is_wanted = |queue: &Value| queue_keys(queue) == wanted;
    if !is_wanted(&serde_json::to_value(&snapshot.queue).unwrap()) {
        until(tab, |item| {
            has(item, |event| {
                event["kind"] == "queueChanged" && is_wanted(&event["queue"])
            })
        })
        .await;
    }
}

/// How often `text` was put into the box, without the looks at what it holds.
pub fn fills(served: &Served, host: &str, text: &str) -> usize {
    let bytes = std::fs::read(served.run.bridge(host).join("commands.jsonl")).unwrap_or_default();
    parse_lines(&bytes)
        .iter()
        .filter(|command| {
            command["type"] == "fill_prompt" && command["over"].is_null() && command["text"] == text
        })
        .count()
}

pub async fn start_turn(served: &Served, running: &mut Running) {
    served.run.say(
        &running.host,
        &[event(
            json!({"kind": "turn_start", "turn": "t1", "session": SESSION}),
        )],
    );
    until(&mut running.tab, |item| {
        has(item, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "replying"
        })
    })
    .await;
}

pub async fn send(
    served: &Served,
    chat: &ChatRef,
    key: &str,
    text: &str,
    images: &[String],
) -> ChatCommandResult {
    let action = json!({"kind": "send", "text": text, "images": images});
    served.command(chat, key, action, None).await.unwrap()
}

/// What the app is told became of the message sent under `key`.
pub async fn send_state(served: &Served, chat: &ChatRef, key: &str) -> ChatSendState {
    let query = ChatSendQuery {
        chat: chat.clone(),
        key: key.into(),
    };
    served
        .app
        .call::<method::ChatSendStateGet>(query)
        .await
        .unwrap()
}

pub async fn add_image(served: &Served, chat: &ChatRef) -> String {
    served
        .app
        .call::<method::ChatAddImage>(AddChatImage {
            instance: chat.instance,
            data: STANDARD.encode(PNG),
            upload: None,
            offset: None,
            total: None,
        })
        .await
        .unwrap()
        .id
}

pub async fn is_listed(served: &Served, chat: &ChatRef) -> bool {
    served
        .app
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap()
        .live
        .iter()
        .any(|entry| &entry.chat == chat)
}
