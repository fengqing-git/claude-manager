//! `chat.list`, `chat.listChanged` and reading back: the live conversations as their runners
//! say, a page of the recent ones from Claude Code's records, older items from memory and then
//! the record, and a conversation that is not open read from its record alone.

use std::path::Path;

use cm_client::ChatWatchItem;
use cm_proto::chat::{
    CannotSend, ChatItem, ChatItemsQuery, ChatListQuery, ChatNeed, ChatOpened, ItemBody,
};
use cm_proto::{ErrorCode, Event, InstancePatch, UpdateInstance, ViewerPlace, method};
use serde_json::json;

use crate::common::next_event;
use crate::support::{
    Chats, event, next, permission, snapshot, turn, turn_start, until, user, user_ref,
};

const RESUMED: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const CLOSED: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const FORK: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";

/// The `uuid` Claude Code's record gives message `index`.
fn uuid(index: usize) -> String {
    format!("00000000-0000-4000-8000-{index:012}")
}

/// A record of `count` messages of the person's, `m0` and on.
fn record(path: &Path, cwd: &str, count: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let lines: String = (0..count)
        .map(|index| {
            let parent = (index > 0).then(|| uuid(index - 1));
            let line = json!({
                "type": "user", "uuid": uuid(index), "parentUuid": parent, "cwd": cwd,
                "timestamp": format!("2026-11-17T08:{:02}:00.000Z", index % 60),
                "message": {"role": "user", "content": format!("m{index}")}
            });
            format!("{line}\n")
        })
        .collect();
    std::fs::write(path, lines).unwrap();
}

impl Chats {
    /// Records of two conversations in the shared folder, read on this computer.
    async fn recorded(&self, resumed: usize) {
        self.cli
            .call::<method::InstanceUpdate>(UpdateInstance {
                id: self.instance,
                patch: InstancePatch {
                    sync_host_sessions: Some(true),
                    ..InstancePatch::default()
                },
            })
            .await
            .unwrap();
        let folder = self.folder();
        let project = self.library().join(cm_conversations::project_key(&folder));
        record(&project.join(format!("{RESUMED}.jsonl")), &folder, resumed);
        record(&project.join(format!("{CLOSED}.jsonl")), &folder, 3);
    }
}

fn text(item: &ChatItem) -> &str {
    match &item.body {
        ItemBody::User { text, .. } | ItemBody::Assistant { text, .. } => text,
        _ => "",
    }
}

#[tokio::test]
async fn the_list_has_the_live_conversations_and_a_page_of_recent_ones() {
    let chats = Chats::start().await;
    chats.recorded(2).await;
    let started = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": false}}))
        .await;
    assert_eq!(started.chat, chats.chat(RESUMED));
    let page = chats
        .app
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap();
    let live: Vec<_> = page
        .live
        .iter()
        .map(|entry| entry.chat.session.as_str())
        .collect();
    let recent: Vec<_> = page
        .recent
        .iter()
        .map(|entry| entry.chat.session.as_str())
        .collect();
    assert_eq!(live, [RESUMED]);
    assert_eq!(recent, [CLOSED], "a live one is not listed twice");
    assert!(!page.live[0].project.is_empty());
    let again = json!({
        "instance": chats.chat_instance(), "folder": chats.folder(), "key": "twice", "text": "",
        "host": chats.host().await, "resume": {"session": RESUMED, "isFork": false},
    });
    let in_use = chats
        .app
        .call::<method::ChatStart>(serde_json::from_value(again).unwrap())
        .await
        .unwrap_err();
    assert_eq!(in_use.code, ErrorCode::ConversationInUse);

    // Coming to need the person is told at once, whole.
    let mut events = chats.cli.subscribe(None).await.unwrap();
    started.script.lines([turn_start("t1"), permission("p1")]);
    let told = next_event(
        &mut events,
        |event| matches!(event, Event::ChatListChanged(changed) if changed.entry.need.is_some()),
    )
    .await;
    let Event::ChatListChanged(changed) = told else {
        unreachable!()
    };
    assert_eq!(changed.entry.chat, started.chat);
    assert!(matches!(
        changed.entry.need,
        Some(ChatNeed::Approval { ref tool, .. }) if tool == "Bash"
    ));
    chats.stop().await;
}

#[tokio::test]
async fn older_items_come_from_memory_then_from_the_record() {
    let chats = Chats::start().await;
    chats.recorded(12).await;
    let started = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": false}}))
        .await;
    for index in [10, 11] {
        let words = format!("m{index}");
        started
            .script
            .lines([user(&words), user_ref(&uuid(index), &words)]);
        started
            .script
            .lines(turn(&format!("t{index}"), &format!("re {index}")));
    }
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let opened = next(&mut watch).await;
    let shown = snapshot(&opened);
    assert_eq!(text(&shown.items[0]), "m10");
    let mut cursor = shown.earlier.clone();
    let mut older: Vec<String> = Vec::new();
    while let Some(at) = cursor {
        let page = chats
            .app
            .call::<method::ChatItems>(ChatItemsQuery {
                chat: started.chat.clone(),
                cursor: at,
                limit: Some(4),
            })
            .await
            .unwrap();
        assert!(page.items.len() <= 4);
        let mut texts: Vec<String> = page
            .items
            .iter()
            .map(|item| text(item).to_owned())
            .collect();
        texts.extend(older);
        older = texts;
        cursor = page.earlier;
    }
    let expected: Vec<String> = (0..10).map(|index| format!("m{index}")).collect();
    assert_eq!(
        older, expected,
        "the record before memory, no gap, none twice"
    );
    chats.stop().await;
}

#[tokio::test]
async fn a_conversation_taken_up_again_holds_nothing_and_its_past_is_a_page_away() {
    let chats = Chats::start().await;
    chats.recorded(5).await;
    let started = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": false}}))
        .await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let shown = snapshot(&next(&mut watch).await).clone();
    assert!(
        shown.items.iter().all(|item| text(item).is_empty()),
        "{shown:?}"
    );
    let page = chats
        .app
        .call::<method::ChatItems>(ChatItemsQuery {
            chat: started.chat.clone(),
            cursor: shown.earlier.expect("the record's latest page"),
            limit: None,
        })
        .await
        .unwrap();
    let texts: Vec<&str> = page.items.iter().map(text).collect();
    assert_eq!(texts, ["m0", "m1", "m2", "m3", "m4"]);
    assert_eq!(page.earlier, None);
    chats.stop().await;
}

#[tokio::test]
async fn a_fork_once_named_leads_into_its_own_record() {
    let chats = Chats::start().await;
    chats.recorded(2).await;
    let project = chats
        .library()
        .join(cm_conversations::project_key(&chats.folder()));
    // Claude Code writes the past a fork was made with into the fork's own record.
    record(&project.join(format!("{FORK}.jsonl")), &chats.folder(), 3);
    let fork = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": true}}))
        .await;
    let mut watch = chats.watch(&fork.chat, "main", ViewerPlace::Tab).await;
    next(&mut watch).await;
    fork.script.line(event(
        json!({"kind": "turn_start", "turn": "f1", "session": FORK}),
    ));
    let named = until(&mut watch, |item| {
        matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(_)))
    })
    .await;
    let shown = snapshot(named.last().unwrap());
    assert_eq!(shown.chat, chats.chat(FORK));
    let page = chats
        .app
        .call::<method::ChatItems>(ChatItemsQuery {
            chat: shown.chat.clone(),
            cursor: shown.earlier.clone().expect("its own record"),
            limit: None,
        })
        .await
        .unwrap();
    let texts: Vec<&str> = page.items.iter().map(text).collect();
    assert_eq!(texts, ["m0", "m1", "m2"]);
    chats.stop().await;
}

#[tokio::test]
async fn a_conversation_that_is_not_open_is_read_from_its_record() {
    let chats = Chats::start().await;
    chats.recorded(2).await;
    let mut watch = chats
        .watch(&chats.chat(CLOSED), "main", ViewerPlace::Preview)
        .await;
    let opened = next(&mut watch).await;
    let shown = snapshot(&opened);
    assert!(!shown.status.is_live);
    assert_eq!(
        shown.status.cannot_send,
        Some(CannotSend::NotRunning),
        "nothing runs it to send to"
    );
    let texts: Vec<&str> = shown.items.iter().map(text).collect();
    assert_eq!(texts, ["m0", "m1", "m2"]);
    let quiet =
        tokio::time::timeout(std::time::Duration::from_millis(300), watch.next_item()).await;
    assert!(
        quiet.is_err() || matches!(quiet, Ok(Some(ChatWatchItem::Desktop(_)))),
        "nothing more comes of a record"
    );
    let refused = chats
        .command(&chats.chat(CLOSED), "s1", json!({"kind": "stop"}), None)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    let unknown = chats
        .watch_after(
            &chats.chat("2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081"),
            "main",
            ViewerPlace::Preview,
            None,
        )
        .await;
    assert!(matches!(unknown, Err(error) if error.code == ErrorCode::NotFound));
    chats.stop().await;
}
