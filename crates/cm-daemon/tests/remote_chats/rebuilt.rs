//! A conversation of the daemon's rebuilt under the app and a phone (stage2.md, 執行者當掉後的
//! 重建): the whole texts of replies and thinking let go before the rebuild read the same, page
//! by page, by the ids viewers were given; the queue's whole messages are the ones the phone
//! queued, taken back by the ids it sees after, and none goes twice; and what the phone is
//! streamed through the rebuild stays within one answer and without what only the desktop gets.

use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_daemon::testing::ChatFault;
use cm_proto::chat::limits::cut_bytes;
use cm_proto::chat::{ChatOpened, ChatRef, ItemTextPage, ItemTextQuery};
use cm_proto::{InstancePatch, UpdateInstance, ViewerPlace, method};
use cm_remote::api::ApiError;
use cm_remote::api::limits::MAX_BODY_BYTES;
use serde_json::{Value, json};

use crate::recovery_support::{QUICK, fills, hello_again, queue_after, rebuilt};
use crate::served::{Served, next};
use crate::setup::Computer;
use crate::support::{SESSION, commands_until, contains, event, file_until};

const PERSON: &str = "00000000-0000-4000-8000-0000000000b1";
const THOUGHT: &str = "00000000-0000-4000-8000-0000000000b2";
const ANSWER: &str = "00000000-0000-4000-8000-0000000000b3";
const AGAIN: &str = "00000000-0000-4000-8000-0000000000b4";
const LATER: &str = "00000000-0000-4000-8000-0000000000b5";
const REF: &str = "00000000-0000-4000-8000-0000000000b6";

/// About `chars` characters that do not repeat, several of them more than one byte long.
fn words(seed: u64, chars: usize) -> String {
    const PIECES: [&str; 8] = ["字", "a", "é", "😀", "\n", " ", "x", "ß"];
    let mut state = seed | 1;
    (0..chars)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            PIECES[(state % 8) as usize]
        })
        .collect()
}

fn folder(served: &Served) -> String {
    crate::common::canonical(served.run.project.path())
        .to_str()
        .unwrap()
        .to_owned()
}

/// Claude Code's record of `SESSION`, as it writes it: `lines` added to what it holds.
fn record(served: &Served, lines: &[Value]) {
    use std::io::Write;
    let project = served
        .run
        .daemon
        .home()
        .join(".claude")
        .join("projects")
        .join(cm_conversations::project_key(&folder(served)));
    std::fs::create_dir_all(&project).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(project.join(format!("{SESSION}.jsonl")))
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn person(served: &Served, uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({
        "type": "user", "uuid": uuid, "parentUuid": parent, "cwd": folder(served),
        "timestamp": "2026-11-21T08:00:00.000Z",
        "message": {"role": "user", "content": text},
    })
}

fn claude(uuid: &str, parent: &str, block: Value) -> Value {
    json!({
        "type": "assistant", "uuid": uuid, "parentUuid": parent,
        "timestamp": "2026-11-21T08:00:01.000Z",
        "message": {"id": format!("msg-{uuid}"), "role": "assistant", "content": [block]},
    })
}

/// A turn the person started with `asked` (`reference` in the record): it thinks, then says.
fn turn(turn: &str, asked: &str, reference: &str, thinking: &str, reply: &str) -> Vec<Value> {
    let piece = |kind: &str, block: &str, text: &str| {
        let chars: Vec<char> = text.chars().collect();
        chars
            .chunks(40_000)
            .map(|piece| {
                let piece: String = piece.iter().collect();
                event(json!({"kind": kind, "turn": turn, "block": block, "text": piece}))
            })
            .collect::<Vec<_>>()
    };
    let mut lines = vec![
        event(json!({"kind": "user", "text": asked, "origin": "composer", "images": 0})),
        event(json!({"kind": "user_ref", "ref": reference, "text": asked})),
        event(json!({"kind": "turn_start", "turn": turn, "session": SESSION})),
    ];
    if !thinking.is_empty() {
        lines.extend(piece("thinking", "0.0", thinking));
    }
    lines.extend(piece("text", "0.1", reply));
    lines.push(event(
        json!({"kind": "turn_end", "turn": turn, "reason": "end_turn", "detail": ""}),
    ));
    lines
}

async fn pages(served: &Served, chat: &ChatRef, item: &str) -> Vec<ItemTextPage> {
    let mut pages = Vec::new();
    let mut offset = 0;
    loop {
        let query = ItemTextQuery {
            chat: chat.clone(),
            item: item.to_owned(),
            offset,
        };
        let page = served
            .app
            .call::<method::ChatItemText>(query)
            .await
            .unwrap_or_else(|error| panic!("{item} from {offset}: {error:?}"));
        let next = page.next;
        pages.push(page);
        match next {
            Some(next) if next > offset => offset = next,
            _ => return pages,
        }
    }
}

fn whole(pages: &[ItemTextPage]) -> String {
    pages.iter().map(|page| page.text.as_str()).collect()
}

async fn until_turn_end(tab: &mut cm_client::ChatWatch) {
    crate::served::until(tab, |item| {
        crate::served::has(item, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "turnEnd"
        })
    })
    .await;
}

/// A conversation taken up in `SESSION` on rebuilding runners, its `claude` past `hello`, a tab
/// watching it; the tab's epoch.
async fn running(computer: &Computer) -> (String, ChatRef, cm_client::ChatWatch, String) {
    computer.served.rebuild_within(QUICK);
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    let mut tab = computer
        .served
        .watch(&started.chat, "main", ViewerPlace::Tab)
        .await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a new viewer gets a snapshot");
    };
    (host, started.chat, tab, snapshot.epoch)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn whole_texts_let_go_before_a_rebuild_read_the_same_after_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let served = &computer.served;
    let thinking = words(11, 40_000);
    let reply = words(12, 150_000);
    let later = words(13, 90_000);
    record(
        served,
        &[
            person(served, PERSON, None, "explain"),
            claude(
                THOUGHT,
                PERSON,
                json!({"type": "thinking", "thinking": thinking, "signature": "s"}),
            ),
            claude(ANSWER, THOUGHT, json!({"type": "text", "text": reply})),
            person(served, AGAIN, Some(ANSWER), "more"),
            claude(LATER, AGAIN, json!({"type": "text", "text": later})),
        ],
    );
    let (host, chat, mut tab, epoch) = running(&computer).await;
    let instance = cm_model::InstanceId::from(chat.instance.as_uuid());
    served
        .run
        .client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: instance,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();

    // The first turn's texts are let go before anything breaks; the second's are still held.
    served
        .run
        .say(&host, &turn("t1", "explain", PERSON, &thinking, &reply));
    until_turn_end(&mut tab).await;
    let reply_pages = pages(served, &chat, "text-t1-0.1").await;
    let thinking_pages = pages(served, &chat, "think-t1-0.0").await;
    assert_eq!(whole(&reply_pages), reply);
    assert!(reply_pages.len() >= 2, "{}", reply_pages.len());
    assert_eq!(whole(&thinking_pages), cut_bytes(&thinking, 64 * 1024));
    let freed = cm_daemon::testing::let_go_of_texts(computer.data(), &chat)
        .await
        .unwrap()
        .expect("the conversation is live");
    assert!(freed > 0);
    assert_eq!(
        pages(served, &chat, "text-t1-0.1").await,
        reply_pages,
        "from the record"
    );
    served
        .run
        .say(&host, &turn("t2", "more", AGAIN, "", &later));
    until_turn_end(&mut tab).await;
    let later_pages = pages(served, &chat, "text-t2-0.1").await;
    assert_eq!(whole(&later_pages), later);

    // The bridge is killed: the conversation is rebuilt, and the ids its viewers were given
    // read the same pages from the record.
    std::fs::write(served.run.bridge(&host).join("kill"), "").unwrap();
    rebuilt(&mut tab, &epoch).await;
    hello_again(served, &host, 2, 2).await;
    assert_eq!(pages(served, &chat, "text-t1-0.1").await, reply_pages);
    assert_eq!(pages(served, &chat, "think-t1-0.0").await, thinking_pages);
    assert_eq!(
        pages(served, &chat, "text-t2-0.1").await,
        later_pages,
        "held until the break"
    );

    // A phone reads the reply, and not the thinking, as before the rebuild.
    let chat_json = serde_json::to_value(&chat).unwrap();
    let first = phone
        .call(
            "chat.itemText",
            json!({"chat": chat_json, "item": "text-t1-0.1"}),
        )
        .await
        .unwrap();
    let shown = first["text"].as_str().unwrap();
    assert!(!shown.is_empty() && reply.starts_with(shown));
    let hidden = phone
        .call(
            "chat.itemText",
            json!({"chat": chat_json, "item": "think-t1-0.0"}),
        )
        .await
        .unwrap_err();
    assert!(matches!(hidden, ApiError::NotFound { .. }), "{hidden:?}");
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_queue_a_phone_takes_back_after_a_rebuild_is_whole_and_goes_once() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (host, chat, mut tab, epoch) = running(&computer).await;
    let served = &computer.served;
    let chat_json = serde_json::to_value(&chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": chat_json}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_start", "turn": "t1", "session": SESSION}),
        )],
    );
    phone
        .until(stream, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "replying"
        })
        .await;
    let first = "先".repeat(3000);
    let second = "後".repeat(2500);
    for (key, text) in [("p-q1", &first), ("p-q2", &second)] {
        let send = json!({"chat": chat_json, "key": key, "action": {"kind": "send", "text": text}});
        let queued = phone.call("chat.command", send).await.unwrap();
        assert_eq!(queued["outcome"], "queued");
    }
    let folder = served.run.daemon.paths.data_dir().join("chats").join(&host);
    file_until(&folder.join("conversation.json"), |bytes| {
        contains(bytes, b"\"p-q2\"")
    })
    .await;

    // `claude` is killed mid-turn: the rebuilt runner holds the queue whole.
    std::fs::write(served.run.ctl_file("claude-1.kill"), "").unwrap();
    let (_, snapshot) = rebuilt(&mut tab, &epoch).await;
    queue_after(&mut tab, &snapshot, &["p-q1", "p-q2"]).await;
    let now = cm_daemon::testing::chat_now(computer.data(), &chat)
        .await
        .unwrap()
        .unwrap();
    let texts: Vec<&str> = now
        .queued
        .iter()
        .map(|queued| queued.text.as_str())
        .collect();
    assert_eq!(texts, [first.as_str(), second.as_str()]);

    // The phone opens it again and takes the first back whole, by the id it sees now.
    let reopened = phone
        .call("chat.open", json!({"chat": chat_json}))
        .await
        .unwrap();
    let queue = reopened["opened"]["queue"].as_array().unwrap().clone();
    let ids: Vec<&str> = queue
        .iter()
        .map(|entry| entry["id"].as_str().unwrap())
        .collect();
    let whole_ids: Vec<&str> = now.queued.iter().map(|queued| queued.id.as_str()).collect();
    assert_eq!(
        ids, whole_ids,
        "the whole messages under the ids viewers see"
    );
    assert!(
        queue[0]["text"].as_str().unwrap().chars().count() < 3000,
        "a preview"
    );
    let back = json!({"chat": chat_json, "key": "p-back",
        "action": {"kind": "unqueue", "entry": ids[0], "isBackToBox": true}});
    let taken = phone.call("chat.command", back).await.unwrap();
    assert_eq!(taken["outcome"], "withdrawn");
    assert_eq!(taken["text"], first.as_str(), "the whole message");

    // Once `claude` is back only the second goes in, once; its key sent again is not queued.
    hello_again(served, &host, 2, 2).await;
    let filled = format!("{second} ");
    commands_until(&served.run.bridge(&host), |command| {
        command["type"] == "fill_prompt" && command["text"] == filled.as_str()
    })
    .await;
    let again =
        json!({"chat": chat_json, "key": "p-q2", "action": {"kind": "send", "text": second}});
    let answered = phone.call("chat.command", again).await.unwrap();
    assert_eq!(answered["outcome"], "queued", "answered as the first time");
    phone.idle(Duration::from_millis(500)).await;
    assert_eq!(fills(served, &host, &filled), 1);
    assert_eq!(fills(served, &host, &format!("{first} ")), 0);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_streamed_through_a_rebuild_gets_what_fits_and_only_what_it_may() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (host, chat, mut tab, epoch) = running(&computer).await;
    let served = &computer.served;
    let chat_json = serde_json::to_value(&chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": chat_json}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    let first_epoch = opened["opened"]["epoch"].as_str().unwrap().to_owned();
    assert_eq!(first_epoch, epoch);

    cm_daemon::testing::break_chat(computer.data(), &chat, ChatFault::Panic)
        .await
        .unwrap()
        .unwrap();
    rebuilt(&mut tab, &epoch).await;
    hello_again(served, &host, 2, 2).await;
    let mut lines = vec![
        event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
        event(json!({"kind": "user", "text": "go", "origin": "composer", "images": 0})),
        event(json!({"kind": "user_ref", "ref": REF, "text": "go"})),
        event(json!({"kind": "thinking", "turn": "t1", "block": "th1", "text": "secret "})),
        event(json!({"kind": "thinking", "turn": "t1", "block": "th1", "text": "zebra"})),
        event(
            json!({"kind": "tool_start", "id": "toolu_1", "tool": "Bash",
            "input": {"command": "cat notes.txt"}, "agent": null}),
        ),
        event(
            json!({"kind": "tool_end", "id": "toolu_1", "isError": false, "text": "the notes",
            "agent": null, "task": null, "worktree": null}),
        ),
    ];
    // Each within a phone's batch, all of them more than one answer to a phone holds.
    for block in 0..15 {
        let words = format!("{}", block % 10).repeat(20_000);
        lines.push(event(
            json!({"kind": "text", "turn": "t1", "block": format!("b{block}"), "text": words}),
        ));
    }
    lines.push(event(
        json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""}),
    ));
    served.run.say(&host, &lines);

    let hidden = [
        REF,
        r#""input":{"command":"cat notes.txt"}"#,
        "the notes",
        "secret ",
        "zebra",
    ];
    // What reached the phone by the time the tab saw the turn end, and a while after.
    until_turn_end(&mut tab).await;
    phone.idle(Duration::from_secs(2)).await;
    let batches: Vec<Value> = phone
        .events
        .iter()
        .filter(|(subscription, _)| *subscription == stream)
        .map(|(_, batch)| batch.clone())
        .collect();
    let mut seen = String::new();
    for batch in &batches {
        let text = batch.to_string();
        assert!(text.len() <= MAX_BODY_BYTES, "{} bytes", text.len());
        seen.push_str(&text);
    }
    assert!(
        batches
            .iter()
            .any(|batch| batch["epoch"] != first_epoch.as_str()
                && batch["events"]
                    .as_array()
                    .is_some_and(|events| !events.is_empty())),
        "the rebuilt runner's log goes on on the same stream"
    );
    for shown in hidden {
        assert!(!seen.contains(shown), "{shown} reached the phone");
    }
    assert!(
        !seen.contains("\"kind\":\"ended\""),
        "never ended for the phone"
    );
    assert!(!seen.contains("appRequest"));

    // Opened again from where it was, the phone gets the rebuilt runner's snapshot, cut to one
    // answer, with what it may see only.
    let again = phone
        .call(
            "chat.open",
            json!({"chat": chat_json, "epoch": first_epoch, "after": 0}),
        )
        .await
        .unwrap();
    let text = again.to_string();
    assert!(text.len() <= MAX_BODY_BYTES, "{} bytes", text.len());
    assert_eq!(again["opened"]["kind"], "snapshot");
    assert_ne!(again["opened"]["epoch"], first_epoch.as_str());
    assert!(
        again["opened"]["earlier"].is_string(),
        "what did not fit is earlier"
    );
    for shown in hidden {
        assert!(!text.contains(shown), "{shown} reached the phone");
    }
    computer.served.stop().await;
}
