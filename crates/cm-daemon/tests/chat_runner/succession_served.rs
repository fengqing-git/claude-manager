//! Conversations that go on under another id, through the chat service on the daemon's runner:
//! a fork, open beside the conversation it came from, named in place by its own `hello`, its
//! viewers following it; and `/clear`, whose successor the same stream follows.

use cm_client::ChatWatchItem;
use cm_proto::chat::{ChatEventBody, ChatListQuery, ChatOpened};
use cm_proto::{ViewerPlace, method};
use serde_json::{Value, json};

use crate::served::{Served, events, eventually, has, next, until};
use crate::support::{NEXT, SESSION, event, file_until, hello};

async fn live(served: &Served) -> Vec<String> {
    let mut sessions: Vec<String> = served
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

fn says(words: &'static str) -> impl Fn(&Value) -> bool {
    move |event| event.to_string().contains(words)
}

fn is_snapshot(item: &ChatWatchItem) -> bool {
    matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(_)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fork_named_by_its_hello_and_its_original_stay_apart() {
    let served = Served::start().await;
    let resume = |is_fork: bool| json!({"resume": {"session": SESSION, "isFork": is_fork}});
    let (first, original) = served.start_chat(resume(false)).await;
    assert_eq!(original.chat.session, SESSION);
    served.hello(&first, 1, SESSION).await;
    let mut tab = served.watch(&original.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;

    let (second, stand_in) = served.start_chat(resume(true)).await;
    assert_ne!(stand_in.chat.session, SESSION, "never the id it came from");
    let args = file_until(&served.run.ctl_file("claude-2.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    assert!(args.ends_with(&["--resume".into(), SESSION.into(), "--fork-session".into()]));
    let mut fork_tab = served.watch(&stand_in.chat, "fork", ViewerPlace::Tab).await;
    next(&mut fork_tab).await;
    assert_eq!(live(&served).await, [SESSION], "a stand-in is not listed");

    served.run.say(&second, &[hello(NEXT)]);
    let items = until(&mut fork_tab, is_snapshot).await;
    let own = cm_proto::chat::ChatRef {
        session: NEXT.into(),
        ..stand_in.chat.clone()
    };
    assert!(
        items
            .iter()
            .any(|item| matches!(item, ChatWatchItem::Followed { chat, .. } if *chat == own)),
        "{items:?}"
    );
    let mut expected = vec![SESSION.to_owned(), NEXT.to_owned()];
    expected.sort();
    eventually(|| async { live(&served).await == expected }).await;

    // Each conversation takes what is sent to it; the stand-in names none now.
    let send = |text: &str| json!({"kind": "send", "text": text});
    served
        .command(&own, "f1", send("for the fork"), None)
        .await
        .unwrap();
    let refused = served
        .command(&stand_in.chat, "f2", send("lost"), None)
        .await
        .unwrap_err();
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("otherChat")
    );
    served.run.say(
        &second,
        &[
            event(json!({"kind": "turn_start", "turn": "f1", "session": NEXT})),
            event(
                json!({"kind": "text", "turn": "f1", "block": "b1", "text": "words of the fork"}),
            ),
            event(json!({"kind": "turn_end", "turn": "f1", "reason": "end_turn", "detail": ""})),
        ],
    );
    until(&mut fork_tab, |item| has(item, says("words of the fork"))).await;
    served.run.say(
        &first,
        &[
            event(json!({"kind": "turn_start", "turn": "o1", "session": SESSION})),
            event(json!({"kind": "text", "turn": "o1", "block": "b1", "text": "words of the original"})),
        ],
    );
    let seen = until(&mut tab, |item| has(item, says("words of the original"))).await;
    assert!(
        seen.iter().all(|item| !has(item, says("words of the fork"))
            && !matches!(item, ChatWatchItem::Followed { .. })),
        "{seen:?}"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clear_goes_on_as_the_next_conversation_on_the_same_stream() {
    let served = Served::start().await;
    let (host, started) = served
        .start_chat(json!({"resume": {"session": SESSION, "isFork": false}}))
        .await;
    served.hello(&host, 1, SESSION).await;
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    served.run.say(
        &host,
        &[
            event(json!({"kind": "command_output", "name": "clear", "args": "", "text": ""})),
            event(json!({"kind": "turn_start", "turn": "t2", "session": NEXT})),
        ],
    );
    let items = until(&mut tab, is_snapshot).await;
    let next_chat = cm_proto::chat::ChatRef {
        session: NEXT.into(),
        ..started.chat.clone()
    };
    assert_eq!(
        events(&items).last().map(|event| event.body.clone()),
        Some(ChatEventBody::Cleared {
            next: next_chat.clone()
        }),
        "the old log ends with where it went"
    );
    assert!(items.iter().any(|item| matches!(item,
        ChatWatchItem::Followed { previous, chat } if *previous == started.chat && *chat == next_chat)));
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = items.last().unwrap() else {
        panic!("the successor's snapshot");
    };
    assert_eq!(snapshot.chat, next_chat);
    eventually(|| async { live(&served).await == [NEXT] }).await;
    let refused = served
        .command(&started.chat, "s1", json!({"kind": "stop"}), None)
        .await
        .unwrap_err();
    assert_eq!(
        refused.params.get("reason").map(String::as_str),
        Some("ended")
    );
    served.stop().await;
}
