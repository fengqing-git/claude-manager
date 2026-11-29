//! What viewers of a live conversation are given: events numbered without a gap, the same again
//! from where a viewer left off, the first answer to a card for every viewer, and a viewer that
//! falls too far behind let go.

use cm_client::ChatWatchItem;
use cm_daemon::testing::watch_chat;
use cm_proto::ViewerPlace;
use cm_proto::chat::{ChatCommandResult, ChatOpened};
use serde_json::{Value, json};

use crate::support::{
    Chats, events, has_event, next, permission, snapshot, text, turn, turn_start, until,
};

fn is_turn_end(event: &Value) -> bool {
    event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "turnEnd"
}

fn seqs(events: &[cm_proto::chat::ChatEvent]) -> Vec<u64> {
    events.iter().map(|event| event.seq).collect()
}

#[tokio::test]
async fn events_come_in_order_and_again_from_where_a_viewer_left_off() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    assert_eq!(watch.viewer(), "main:tab");
    let opened = next(&mut watch).await;
    let first = snapshot(&opened).next;
    let epoch = snapshot(&opened).epoch.clone();
    started.script.lines(turn("t1", "one"));
    let items = until(&mut watch, |item| has_event(item, is_turn_end)).await;
    let seen = seqs(&events(&items));
    assert_eq!(seen, (first..first + seen.len() as u64).collect::<Vec<_>>());
    drop(watch);

    // What happened while nobody watched comes as events after the last one it had.
    started.script.lines(turn("t2", "two"));
    let last = *seen.last().unwrap();
    let mut again = chats
        .watch_after(
            &started.chat,
            "main",
            ViewerPlace::Tab,
            Some((epoch.clone(), last)),
        )
        .await
        .unwrap();
    let opened = next(&mut again).await;
    let ChatWatchItem::Opened(ChatOpened::Events { events: missed, .. }) = &opened else {
        panic!("not the events it missed: {opened:?}");
    };
    assert_eq!(missed.first().map(|event| event.seq), Some(last + 1));
    let mut all = vec![opened.clone()];
    if !missed
        .iter()
        .any(|event| is_turn_end(&serde_json::to_value(&event.body).unwrap()))
    {
        all.extend(until(&mut again, |item| has_event(item, is_turn_end)).await);
    }
    let after = seqs(&events(&all));
    assert_eq!(
        after,
        (last + 1..last + 1 + after.len() as u64).collect::<Vec<_>>(),
        "none missing, none twice"
    );

    // A log this daemon no longer has opens as a snapshot.
    let stale = chats
        .watch_after(
            &started.chat,
            "main",
            ViewerPlace::Preview,
            Some(("another".into(), 3)),
        )
        .await
        .unwrap();
    let mut stale = stale;
    assert_eq!(snapshot(&next(&mut stale).await).epoch, epoch);
    chats.stop().await;
}

#[tokio::test]
async fn the_first_answer_counts_and_every_viewer_sees_it() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let mut tab = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let mut preview = chats
        .watch(&started.chat, "main", ViewerPlace::Preview)
        .await;
    next(&mut tab).await;
    next(&mut preview).await;
    started.script.lines([turn_start("t1"), permission("p1")]);
    let is_card =
        |event: &Value| event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "card";
    let items = until(&mut tab, |item| has_event(item, is_card)).await;
    let card = events(&items)
        .into_iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .find(|event| is_card(event))
        .unwrap()["item"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    until(&mut preview, |item| has_event(item, is_card)).await;

    let allow = json!({"kind": "answer", "card": card, "answer": {"kind": "permission", "decision": "allow"}});
    let deny = json!({"kind": "answer", "card": card, "answer": {"kind": "permission", "decision": "deny"}});
    let first = chats
        .command(&started.chat, "a1", allow.clone(), Some("main:tab"))
        .await
        .unwrap();
    assert_eq!(first, ChatCommandResult::Done);
    let second = chats
        .command(&started.chat, "a2", deny, Some("main:preview"))
        .await
        .unwrap();
    let ChatCommandResult::AlreadyAnswered { item } = second else {
        panic!("the second answer counted: {second:?}");
    };
    let shown = serde_json::to_value(&item).unwrap();
    assert_eq!(shown["body"]["state"]["state"], "answered");
    assert_eq!(shown["body"]["state"]["answer"]["decision"], "allow");
    // The same key again is the first answer again, not a second one.
    let repeated = chats
        .command(&started.chat, "a1", allow, Some("main:tab"))
        .await
        .unwrap();
    assert_eq!(repeated, ChatCommandResult::Done);
    assert_eq!(
        started.script.sent("answer").len(),
        1,
        "the bridge heard one answer"
    );

    let is_answered = |event: &Value| {
        event["kind"] == "itemChanged" && event["item"]["body"]["state"]["state"] == "answered"
    };
    until(&mut tab, |item| has_event(item, is_answered)).await;
    until(&mut preview, |item| has_event(item, is_answered)).await;
    // A command may name only a window's place.
    let refused = chats
        .command(
            &started.chat,
            "a3",
            json!({"kind": "stop"}),
            Some("phone-x"),
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::InvalidRequest);
    chats.stop().await;
}

#[tokio::test]
async fn a_viewer_that_falls_too_far_behind_is_told_where_to_go_on() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let data = chats.daemon.paths.data_dir();
    let mut slow = watch_chat(data, "slow", started.chat.clone())
        .await
        .unwrap()
        .unwrap();
    let opened: Value = slow.opened();
    let first = opened["opened"]["next"].as_u64().unwrap();
    // About 12 MiB of events that nobody reads.
    let block = "x".repeat(60 * 1024);
    started.script.line(turn_start("t1"));
    for index in 0..100 {
        started
            .script
            .line(text("t1", &format!("b{index}"), &block));
    }
    let mut seqs = Vec::new();
    let lagged = loop {
        let frame = tokio::time::timeout(crate::support::WAIT, slow.next())
            .await
            .expect("a push in time")
            .expect("told before it ends");
        if let Some(next) = frame.get("lagged") {
            break next["next"].as_u64().unwrap();
        }
        for event in frame["events"]["events"].as_array().into_iter().flatten() {
            seqs.push(event["seq"].as_u64().unwrap());
        }
    };
    assert_eq!(seqs, (first..first + seqs.len() as u64).collect::<Vec<_>>());
    assert_eq!(lagged, first + seqs.len() as u64, "it goes on right after");
    assert!(slow.next().await.is_none(), "and is let go");
    chats.stop().await;
}
