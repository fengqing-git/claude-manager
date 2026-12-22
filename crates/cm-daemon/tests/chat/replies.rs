//! Claude's replies and thinking whose whole texts memory let go of, because nobody watched a
//! large conversation or the texts outgrew what memory keeps, come back from Claude Code's
//! record word for word, page by page as memory gave them: in a resumed conversation, a fork,
//! either side of `/clear` and after a restart. One the record does not hold says so.

use cm_model::InstanceId;
use cm_proto::chat::{ChatRef, ChatSnapshot, ItemBody, ItemTextPage, ItemTextQuery};
use cm_proto::{ApiError, ErrorCode, InstancePatch, UpdateInstance, ViewerPlace, method};
use serde_json::{Value, json};

use crate::support::{Chats, Started, event, eventually, next, snapshot, user, user_ref};

const SESSION: &str = "7c1d2e3f-4a5b-4c6d-8e7f-9a0b1c2d3e4f";
const PERSON: &str = "00000000-0000-4000-8000-0000000000a1";
const THOUGHT: &str = "00000000-0000-4000-8000-0000000000a2";
const ANSWER: &str = "00000000-0000-4000-8000-0000000000a3";
const MIB: usize = 1024 * 1024;

/// About `chars` characters that do not repeat, several of them more than one byte long.
pub fn words(seed: u64, chars: usize) -> String {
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

/// The conversation view of the account is on, so its records are read on this computer.
pub async fn sync_on(chats: &Chats, account: InstanceId) {
    chats
        .cli
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: account,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
}

pub fn person(chats: &Chats, uuid: &str, parent: Option<&str>, text: &str) -> Value {
    json!({
        "type": "user", "uuid": uuid, "parentUuid": parent, "cwd": chats.folder(),
        "timestamp": "2026-11-17T08:00:00.000Z",
        "message": {"role": "user", "content": text},
    })
}

/// An assistant record of one block, as Claude Code writes them.
pub fn claude(uuid: &str, parent: &str, block: Value) -> Value {
    json!({
        "type": "assistant", "uuid": uuid, "parentUuid": parent,
        "timestamp": "2026-11-17T08:00:01.000Z",
        "message": {"id": format!("msg-{uuid}"), "role": "assistant", "content": [block]},
    })
}

pub fn said(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

pub fn thought(text: &str) -> Value {
    json!({"type": "thinking", "thinking": text, "signature": "s"})
}

/// Claude Code's record of `session`, `lines` added to what it holds.
pub fn record(chats: &Chats, session: &str, lines: &[Value]) {
    use std::io::Write;
    let project = chats
        .library()
        .join(cm_conversations::project_key(&chats.folder()));
    std::fs::create_dir_all(&project).unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(project.join(format!("{session}.jsonl")))
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

/// The plugin's events for a block of `kind` (`text`, `thinking`), in pieces as it streams.
pub fn streamed(turn: &str, kind: &str, block: &str, text: &str) -> Vec<Value> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(40_000)
        .map(|piece| {
            let piece: String = piece.iter().collect();
            event(json!({"kind": kind, "turn": turn, "block": block, "text": piece}))
        })
        .collect()
}

/// A turn the person started with `asked` (`reference` in the record) that thinks, then says.
pub fn turn(turn: &str, asked: &str, reference: &str, thinking: &str, reply: &str) -> Vec<Value> {
    let mut lines = vec![
        user(asked),
        user_ref(reference, asked),
        event(json!({"kind": "turn_start", "turn": turn})),
    ];
    if !thinking.is_empty() {
        lines.extend(streamed(turn, "thinking", "0.0", thinking));
    }
    lines.extend(streamed(turn, "text", "0.1", reply));
    lines.push(event(
        json!({"kind": "turn_end", "turn": turn, "reason": "answer", "detail": ""}),
    ));
    lines
}

/// Every page of an item's text, from the start.
pub async fn pages(
    chats: &Chats,
    chat: &ChatRef,
    item: &str,
) -> Result<Vec<ItemTextPage>, ApiError> {
    let mut pages = Vec::new();
    let mut offset = 0;
    loop {
        let query = ItemTextQuery {
            chat: chat.clone(),
            item: item.to_owned(),
            offset,
        };
        let page = chats.app.call::<method::ChatItemText>(query).await?;
        let next = page.next;
        pages.push(page);
        match next {
            Some(next) if next > offset => offset = next,
            _ => return Ok(pages),
        }
    }
}

pub fn whole(pages: &[ItemTextPage]) -> String {
    pages.iter().map(|page| page.text.as_str()).collect()
}

/// The items that hold only the start of their text: the replies', then the thinking's.
pub fn cut_items(shown: &ChatSnapshot) -> (Vec<String>, Vec<String>) {
    let (mut replies, mut thinking) = (Vec::new(), Vec::new());
    for item in &shown.items {
        match &item.body {
            ItemBody::Assistant {
                text_total: Some(_),
                ..
            } => replies.push(item.id.clone()),
            ItemBody::Thinking {
                text_total: Some(_),
                ..
            } => thinking.push(item.id.clone()),
            _ => {}
        }
    }
    (replies, thinking)
}

/// Nobody watches a conversation past 24 MiB: it lets its whole texts go.
pub async fn shed(started: &Started) {
    started.script.set_bytes(25 * MIB);
    eventually(|| async { started.script.sheds() > 0 }).await;
}

pub async fn shown(chats: &Chats, chat: &ChatRef) -> ChatSnapshot {
    let mut watch = chats.watch(chat, "main", ViewerPlace::Tab).await;
    snapshot(&next(&mut watch).await).clone()
}

#[tokio::test]
async fn a_reply_and_its_thinking_come_back_from_the_record_word_for_word() {
    let chats = Chats::start().await;
    sync_on(&chats, chats.instance).await;
    // Past what an item holds; the reply takes two pages, the thinking past what memory keeps.
    let thinking = words(1, 40_000);
    let reply = words(2, 150_000);
    record(
        &chats,
        SESSION,
        &[
            person(&chats, PERSON, None, "explain"),
            claude(THOUGHT, PERSON, thought(&thinking)),
            claude(ANSWER, THOUGHT, said(&reply)),
        ],
    );
    let started = chats
        .start_chat_with(json!({"resume": {"session": SESSION, "isFork": false}}))
        .await;
    started
        .script
        .lines(turn("t1", "explain", PERSON, &thinking, &reply));
    let (replies, thoughts) = cut_items(&shown(&chats, &started.chat).await);
    let (reply_id, thinking_id) = (&replies[0], &thoughts[0]);
    let reply_pages = pages(&chats, &started.chat, reply_id).await.unwrap();
    let thinking_pages = pages(&chats, &started.chat, thinking_id).await.unwrap();
    assert_eq!(whole(&reply_pages), reply);
    assert!(reply_pages.len() >= 2, "{}", reply_pages.len());
    let kept = cm_proto::chat::limits::cut_bytes(&thinking, 64 * 1024);
    assert_eq!(whole(&thinking_pages), kept, "thinking past 64 KiB is cut");

    shed(&started).await;
    let again = pages(&chats, &started.chat, reply_id).await.unwrap();
    assert_eq!(again, reply_pages, "the same pages, from the record");
    let again = pages(&chats, &started.chat, thinking_id).await.unwrap();
    assert_eq!(again, thinking_pages);
    // A viewer without `terminal`, as a phone is, reads the reply and not the thinking.
    let first = |item: &str| ItemTextQuery {
        chat: started.chat.clone(),
        item: item.to_owned(),
        offset: 0,
    };
    let phone = chats
        .cli
        .call::<method::ChatItemText>(first(reply_id))
        .await
        .unwrap();
    assert_eq!(phone, reply_pages[0]);
    let hidden = chats
        .cli
        .call::<method::ChatItemText>(first(thinking_id))
        .await
        .unwrap_err();
    assert_eq!(hidden.code, ErrorCode::NotFound);
    // A page from the middle, and the same page twice.
    let query = ItemTextQuery {
        chat: started.chat.clone(),
        item: reply_id.clone(),
        offset: reply_pages[0].next.unwrap(),
    };
    for _ in 0..2 {
        let page = chats
            .app
            .call::<method::ChatItemText>(query.clone())
            .await
            .unwrap();
        assert_eq!(page, reply_pages[1]);
    }
    chats.stop().await;
}

#[tokio::test]
async fn a_reply_the_record_does_not_hold_says_so() {
    let chats = Chats::start().await;
    sync_on(&chats, chats.instance).await;
    let reply = words(3, 60_000);
    // The record's reply differs in its last character alone; its length is the same.
    let mut other = reply.clone();
    let last = other.pop().unwrap();
    other.push(if last == 'a' { 'b' } else { 'a' });
    other.extend(std::iter::repeat_n('a', last.len_utf8() - 1));
    assert_eq!(other.len(), reply.len());
    record(
        &chats,
        SESSION,
        &[
            person(&chats, PERSON, None, "explain"),
            claude(ANSWER, PERSON, said(&other)),
        ],
    );
    let started = chats
        .start_chat_with(json!({"resume": {"session": SESSION, "isFork": false}}))
        .await;
    started
        .script
        .lines(turn("t1", "explain", PERSON, "", &reply));
    let (replies, _) = cut_items(&shown(&chats, &started.chat).await);
    let from_memory = pages(&chats, &started.chat, &replies[0]).await.unwrap();
    assert_eq!(whole(&from_memory), reply);

    shed(&started).await;
    let refused = pages(&chats, &started.chat, &replies[0]).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    assert_eq!(refused.param("what"), Some("text"));
    assert_eq!(refused.param("reason"), Some("notInRecord"));
    // An item that never was is another thing.
    let unknown = pages(&chats, &started.chat, "text-none-0.1")
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    assert_eq!(unknown.param("what"), Some("item"));
    chats.stop().await;
}
