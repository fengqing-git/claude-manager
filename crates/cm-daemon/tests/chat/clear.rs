//! `/clear`: the same `claude` goes on as another conversation, on the same stream; the one it
//! ended stays readable, and leads on to the next, until nobody watched it for a while.

use cm_client::ChatWatchItem;
use cm_proto::chat::{ChatEventBody, ChatListQuery, ChatOpened};
use cm_proto::{ErrorCode, ViewerPlace, method};
use serde_json::json;

use crate::support::{Chats, KEPT, TICK, event, events, next, snapshot, turn, until, user};

const NEXT: &str = "44444444-2222-4333-8444-555555555555";

fn cleared(script: &cm_daemon::testing::ScriptedConversation) {
    script.lines([
        event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" })),
        user("after"),
        event(json!({ "kind": "turn_start", "turn": "t2", "session": NEXT })),
    ]);
}

#[tokio::test]
async fn a_viewer_follows_the_conversation_on_after_clear() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut watch).await;
    started.script.lines(turn("t1", "before"));
    cleared(&started.script);
    let items = until(&mut watch, |item| {
        matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(_)))
    })
    .await;
    let last = events(&items).pop().map(|event| event.body);
    let next_chat = chats.chat(NEXT);
    assert_eq!(
        last,
        Some(ChatEventBody::Cleared {
            next: next_chat.clone()
        }),
        "the old log ends with where it went"
    );
    let followed = items
        .iter()
        .find_map(|item| match item {
            ChatWatchItem::Followed { previous, chat } => Some((previous.clone(), chat.clone())),
            _ => None,
        })
        .expect("told it followed");
    assert_eq!(followed, (started.chat.clone(), next_chat.clone()));
    let successor = snapshot(items.last().unwrap());
    assert_eq!(successor.chat, next_chat);
    let texts: Vec<String> = successor
        .items
        .iter()
        .map(|item| serde_json::to_value(item).unwrap()["body"]["text"].to_string())
        .collect();
    assert!(texts.iter().any(|text| text.contains("after")), "{texts:?}");

    // The list knows it by its new id; commands to the old one are refused.
    let page = chats
        .app
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap();
    let live: Vec<_> = page.live.iter().map(|entry| entry.chat.clone()).collect();
    assert_eq!(live, std::slice::from_ref(&next_chat));
    let refused = chats
        .command(&started.chat, "s1", json!({"kind": "stop"}), None)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    chats.stop().await;
}

#[tokio::test]
async fn the_conversation_clear_ended_is_kept_while_watched_then_let_go() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    started.script.lines(turn("t1", "before"));
    cleared(&started.script);
    let next_chat = chats.chat(NEXT);
    crate::support::eventually(|| async {
        chats.runners.conversation(&started.host).unwrap().chat() == next_chat
    })
    .await;

    // Opened later, the old conversation gives its own log, then leads on to the next.
    let mut old = chats
        .watch(&started.chat, "main", ViewerPlace::Preview)
        .await;
    let first = next(&mut old).await;
    assert_eq!(snapshot(&first).chat, started.chat);
    let items = until(&mut old, |item| matches!(item, ChatWatchItem::Opened(_))).await;
    assert!(matches!(
        &items[0],
        ChatWatchItem::Followed { chat, .. } if *chat == next_chat
    ));
    assert_eq!(snapshot(items.last().unwrap()).chat, next_chat);
    drop(old);

    // Nobody watched it for a while: it is read from its record now, which only the account's
    // Linux could have, and that does not run.
    tokio::time::sleep(KEPT + TICK * 4).await;
    crate::support::eventually(|| async {
        let watched = chats
            .watch_after(&started.chat, "main", ViewerPlace::Preview, None)
            .await;
        matches!(watched, Err(error) if error.code == ErrorCode::InstanceNotRunning)
    })
    .await;
    chats.stop().await;
}
