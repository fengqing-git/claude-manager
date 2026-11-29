//! A fork goes by a stand-in the runner makes until its plugin names its own session, never by
//! the id it came from: its start answers at once with the stand-in, which is not listed; once
//! named its viewers follow it (`followed`, then its snapshot) and the stand-in answers only
//! `otherChat`. Nothing of the conversation it came from, open in another tab, mixes with it:
//! not the list, not commands, not what viewers are given.

use cm_client::{ChatWatchItem, Client};
use cm_daemon::testing::ready_and_hello;
use cm_proto::chat::{ChatListQuery, ChatOpened, ChatStarted};
use cm_proto::{ViewerPlace, method};
use serde_json::json;

use crate::support::{
    Chats, app_options, event, eventually, has_event, next, snapshot, turn, turn_start, until,
};

const ORIGIN: &str = "5a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
const FORK: &str = "6b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e";

async fn live(chats: &Chats) -> Vec<String> {
    let mut sessions: Vec<String> = chats
        .app
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap()
        .live
        .into_iter()
        .map(|entry| entry.chat.session)
        .collect();
    sessions.sort();
    sessions
}

fn says(item: &ChatWatchItem, words: &str) -> bool {
    has_event(item, |event| event.to_string().contains(words))
}

#[tokio::test]
async fn a_fork_and_the_conversation_it_came_from_stay_apart() {
    let chats = Chats::start().await;
    let original = chats
        .start_chat_with(json!({"resume": {"session": ORIGIN, "isFork": false}}))
        .await;
    let mut tab = chats.watch(&original.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;

    let host = chats.host().await;
    let params = json!({
        "instance": chats.chat_instance(), "folder": chats.folder(), "key": "fork", "text": "",
        "host": host, "resume": {"session": ORIGIN, "isFork": true},
    });
    let app = Client::connect(&app_options(&chats.daemon)).await.unwrap();
    let stand_in: ChatStarted = app
        .call::<method::ChatStart>(serde_json::from_value(params).unwrap())
        .await
        .unwrap();
    let fork = chats.runners.conversation(&host).unwrap();
    assert_eq!(fork.started_with()["isFork"], true);
    assert_eq!(
        fork.started_with()["session"],
        ORIGIN,
        "it forks the original"
    );
    assert_ne!(stand_in.chat, original.chat, "never the id it came from");
    assert_ne!(stand_in.chat, chats.chat(FORK));
    assert_eq!(
        fork.chat(),
        stand_in.chat,
        "the start answers with the stand-in"
    );
    let mut forked = chats.watch(&stand_in.chat, "fork", ViewerPlace::Tab).await;
    next(&mut forked).await;
    fork.lines(ready_and_hello());
    assert_eq!(live(&chats).await, [ORIGIN], "a stand-in is not listed");

    // Its first turn names it: its viewer follows it to its own id.
    fork.lines([event(
        json!({ "kind": "turn_start", "turn": "f1", "session": FORK }),
    )]);
    let items = until(&mut forked, |item| {
        matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(_)))
    })
    .await;
    let own = chats.chat(FORK);
    assert!(
        items.iter().any(|item| matches!(item,
            ChatWatchItem::Followed { chat, .. } if *chat == own)),
        "{items:?}"
    );
    assert_eq!(snapshot(items.last().unwrap()).chat, own);
    eventually(|| async { live(&chats).await == [ORIGIN, FORK] }).await;

    // Commands reach the conversation they name; the stand-in is no conversation now.
    original.script.line(turn_start("t1"));
    let stop = json!({"kind": "stop"});
    chats
        .command(&original.chat, "s1", stop.clone(), None)
        .await
        .unwrap();
    assert_eq!(original.script.sent("abort").len(), 1);
    assert!(fork.sent("abort").is_empty());
    chats.command(&own, "s2", stop.clone(), None).await.unwrap();
    assert_eq!(fork.sent("abort").len(), 1);
    assert_eq!(original.script.sent("abort").len(), 1);
    let refused = chats
        .command(&stand_in.chat, "s3", stop, None)
        .await
        .unwrap_err();
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("otherChat")
    );

    // Viewers are given their own conversation only.
    fork.lines(turn("f2", "words of the fork"));
    let mut own_view = chats.watch(&own, "main", ViewerPlace::Preview).await;
    let opened = next(&mut own_view).await;
    assert_eq!(snapshot(&opened).chat, own);
    original.script.lines(turn("t2", "words of the original"));
    let seen = until(&mut tab, |item| says(item, "words of the original")).await;
    assert!(
        seen.iter().all(|item| !says(item, "words of the fork")
            && !matches!(item, ChatWatchItem::Followed { .. })),
        "{seen:?}"
    );
    let mut again = chats.watch(&original.chat, "other", ViewerPlace::Tab).await;
    assert_eq!(snapshot(&next(&mut again).await).chat, original.chat);
    chats.stop().await;
}
