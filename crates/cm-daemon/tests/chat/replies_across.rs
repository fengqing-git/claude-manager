//! Replies whose whole texts memory let go of come back from the record in a fork, on both
//! sides of `/clear` and after a restart, each from its own conversation's record; one whose
//! record is written only later says so until then.

use std::time::{Duration, Instant};

use cm_proto::chat::ChatRef;
use cm_proto::{ErrorCode, ViewerPlace};
use serde_json::{Value, json};

use crate::replies::{
    claude, cut_items, pages, person, record, said, shed, shown, streamed, sync_on, turn, whole,
    words,
};
use crate::support::{Chats, WAIT, event, eventually, next, snapshot, user, user_ref};

const ORIGIN: &str = "5a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";
const FORK: &str = "6b2c3d4e-5f6a-4b7c-8d9e-0f1a2b3c4d5e";
const NEXT: &str = "44444444-2222-4333-8444-555555555555";

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

/// `lines` with their turn's start naming `session`, as the first turn of a fork or after
/// `/clear` does.
fn named(mut lines: Vec<Value>, session: &str) -> Vec<Value> {
    for line in &mut lines {
        if line["event"]["kind"] == "turn_start" {
            line["event"]["session"] = session.into();
        }
    }
    lines
}

#[tokio::test]
async fn a_forks_reply_comes_back_from_the_forks_own_record() {
    let chats = Chats::start().await;
    sync_on(&chats, chats.instance).await;
    let earlier = words(10, 50_000);
    let past = [
        person(&chats, &uuid(1), None, "before"),
        claude(&uuid(2), &uuid(1), said(&earlier)),
    ];
    record(&chats, ORIGIN, &past);
    let reply = words(11, 80_000);
    // The fork's record holds what it came from, and then its own.
    let mut forked = past.to_vec();
    forked.extend([
        person(&chats, &uuid(3), Some(&uuid(2)), "and then"),
        claude(&uuid(4), &uuid(3), said(&reply)),
    ]);
    record(&chats, FORK, &forked);

    let stand_in = chats
        .start_chat_with(json!({"resume": {"session": ORIGIN, "isFork": true}}))
        .await;
    let lines = named(turn("f1", "and then", &uuid(3), "", &reply), FORK);
    stand_in.script.lines(lines);
    let fork = chats.chat(FORK);
    eventually(|| async { stand_in.script.chat() == fork }).await;
    let (replies, _) = cut_items(&shown(&chats, &fork).await);
    let from_memory = pages(&chats, &fork, &replies[0]).await.unwrap();
    assert_eq!(whole(&from_memory), reply);

    shed(&stand_in).await;
    assert_eq!(
        pages(&chats, &fork, &replies[0]).await.unwrap(),
        from_memory
    );
    chats.stop().await;
}

#[tokio::test]
async fn replies_on_either_side_of_clear_come_back_from_their_own_records() {
    // The conversation `/clear` ends is read last, after mebibytes of the next one: it stays
    // until then however slow the computer, not only the moment `KEPT` gives.
    let chats = Chats::start_keeping(WAIT).await;
    sync_on(&chats, chats.instance).await;
    let started = chats.start_chat().await;
    let first = started.chat.clone();
    // Five replies of nearly 2 MiB: past the 8 MiB of whole texts memory keeps, so the first
    // is let go as the last ends.
    let replies: Vec<String> = (0..5).map(|at| words(20 + at, 1_000_000)).collect();
    let mut lines = vec![
        user("long"),
        user_ref(&uuid(1), "long"),
        event(json!({"kind": "turn_start", "turn": "t1"})),
    ];
    for (at, reply) in replies.iter().enumerate() {
        lines.extend(streamed("t1", "text", &format!("0.{at}"), reply));
    }
    lines.push(event(
        json!({"kind": "turn_end", "turn": "t1", "reason": "answer", "detail": ""}),
    ));
    started.script.lines(lines);
    // Its record is written later than memory let it go: until then it says so.
    record(
        &chats,
        &first.session,
        &[person(&chats, &uuid(1), None, "long")],
    );
    let let_go = "text-t1-0.0";
    let early = pages(&chats, &first, let_go).await.unwrap_err();
    assert_eq!(
        (early.code, early.param("reason")),
        (ErrorCode::NotFound, Some("notInRecord"))
    );
    let mut parent = uuid(1);
    for (at, reply) in replies.iter().enumerate() {
        let id = uuid(10 + at as u32);
        record(&chats, &first.session, &[claude(&id, &parent, said(reply))]);
        parent = id;
    }
    assert_eq!(
        whole(&pages(&chats, &first, let_go).await.unwrap()),
        replies[0]
    );
    let kept = pages(&chats, &first, "text-t1-0.4").await.unwrap();
    assert_eq!(whole(&kept), replies[4], "still in memory");

    // `/clear`: the same `claude` goes on as `NEXT`, whose reply memory then lets go.
    let after = words(30, 70_000);
    record(
        &chats,
        NEXT,
        &[
            person(&chats, &uuid(40), None, "after"),
            claude(&uuid(41), &uuid(40), said(&after)),
        ],
    );
    started.script.lines([event(
        json!({"kind": "command_output", "name": "clear", "args": "", "text": ""}),
    )]);
    started
        .script
        .lines(named(turn("t2", "after", &uuid(40), "", &after), NEXT));
    let next_chat = chats.chat(NEXT);
    eventually(|| async { started.script.chat() == next_chat }).await;
    let (cut, _) = cut_items(&shown(&chats, &next_chat).await);
    let from_memory = pages(&chats, &next_chat, &cut[0]).await.unwrap();
    assert_eq!(whole(&from_memory), after);
    shed(&started).await;
    assert_eq!(
        pages(&chats, &next_chat, &cut[0]).await.unwrap(),
        from_memory
    );
    // The conversation `/clear` ended still reads from its own record.
    assert_eq!(
        whole(&pages(&chats, &first, let_go).await.unwrap()),
        replies[0]
    );
    chats.stop().await;
}

#[tokio::test]
async fn after_a_restart_the_record_still_gives_every_reply_whole() {
    let chats = Chats::start().await;
    sync_on(&chats, chats.instance).await;
    let before = words(50, 90_000);
    record(
        &chats,
        ORIGIN,
        &[
            person(&chats, &uuid(1), None, "one"),
            claude(&uuid(2), &uuid(1), said(&before)),
        ],
    );
    let resume = json!({"resume": {"session": ORIGIN, "isFork": false}});
    let started = chats.start_chat_with(resume.clone()).await;
    started
        .script
        .lines(turn("t1", "one", &uuid(1), "", &before));
    let chat: ChatRef = started.chat.clone();
    shed(&started).await;
    let (cut, _) = cut_items(&shown(&chats, &chat).await);
    assert_eq!(whole(&pages(&chats, &chat, &cut[0]).await.unwrap()), before);

    let chats = chats.restart().await;
    // Memory went with the daemon: the id it gave is no item now. The record's own is.
    let gone = pages(&chats, &chat, &cut[0]).await.unwrap_err();
    assert_eq!(
        (gone.code, gone.param("what")),
        (ErrorCode::NotFound, Some("item"))
    );
    let mut watch = chats.watch(&chat, "main", ViewerPlace::Tab).await;
    let recorded = snapshot(&next(&mut watch).await).clone();
    assert!(!recorded.status.is_live);
    drop(watch);
    let (from_record, _) = cut_items(&recorded);
    assert_eq!(
        whole(&pages(&chats, &chat, &from_record[0]).await.unwrap()),
        before
    );

    // [繼續]: a new engine takes the session up; what it lets go comes back from the record.
    let later = words(51, 90_000);
    record(
        &chats,
        ORIGIN,
        &[
            person(&chats, &uuid(3), Some(&uuid(2)), "two"),
            claude(&uuid(4), &uuid(3), said(&later)),
        ],
    );
    let again = chats.start_chat_with(resume).await;
    assert_eq!(again.chat, chat);
    again.script.lines(turn("t2", "two", &uuid(3), "", &later));
    let shown_now = shown(&chats, &chat).await;
    let (cut, _) = cut_items(&shown_now);
    let id = cut
        .iter()
        .find(|id| id.starts_with("text-t2"))
        .unwrap()
        .clone();
    let from_memory = pages(&chats, &chat, &id).await.unwrap();
    assert_eq!(whole(&from_memory), later);
    shed(&again).await;
    assert_eq!(pages(&chats, &chat, &id).await.unwrap(), from_memory);
    chats.stop().await;
}

/// Run alone for the figures: `cargo test -p cm-daemon --features fake --test chat
/// a_mebibyte -- --nocapture`. A debug build; a release one reads faster.
#[tokio::test]
async fn a_mebibyte_reply_reads_back_in_good_time() {
    let chats = Chats::start().await;
    sync_on(&chats, chats.instance).await;
    let reply = words(60, 560_000);
    assert!(reply.len() > 1024 * 1024 - 64 * 1024, "{}", reply.len());
    // Records as long as the reply after it, that the search may have to look in.
    let mut lines = vec![
        person(&chats, &uuid(1), None, "long"),
        claude(&uuid(2), &uuid(1), said(&reply)),
    ];
    for at in 0..16 {
        let input = json!({"file_path": "/a", "content": words(70 + at, 560_000)});
        let call =
            json!({"type": "tool_use", "id": format!("c{at}"), "name": "Write", "input": input});
        lines.push(claude(&uuid(10 + at as u32), &uuid(2), call));
    }
    record(&chats, ORIGIN, &lines);
    let started = chats
        .start_chat_with(json!({"resume": {"session": ORIGIN, "isFork": false}}))
        .await;
    started
        .script
        .lines(turn("t1", "long", &uuid(1), "", &reply));
    let (cut, _) = cut_items(&shown(&chats, &started.chat).await);
    let from_memory = pages(&chats, &started.chat, &cut[0]).await.unwrap();
    shed(&started).await;
    let at = Instant::now();
    let first = pages(&chats, &started.chat, &cut[0]).await.unwrap();
    let first_took = at.elapsed();
    let at = Instant::now();
    let second = pages(&chats, &started.chat, &cut[0]).await.unwrap();
    let second_took = at.elapsed();
    eprintln!(
        "reading back a {} KiB reply in {} pages: {:.1} ms the first time (the record indexed and \
         searched), {:.1} ms again",
        reply.len() / 1024,
        first.len(),
        first_took.as_secs_f64() * 1000.0,
        second_took.as_secs_f64() * 1000.0,
    );
    assert_eq!(first, from_memory);
    assert_eq!(second, from_memory);
    assert!(first_took < Duration::from_secs(10), "{first_took:?}");
    chats.stop().await;
}
