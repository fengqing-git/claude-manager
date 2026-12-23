//! `chat.list`, `chat.listChanged` and reading back: the live conversations as their runners
//! say, a page of the recent ones from Claude Code's records, older items from memory and then
//! the record, on this computer or in the account's Linux, and a conversation that is not open
//! read from its record alone.

use std::path::Path;

use cm_client::ChatWatchItem;
use cm_daemon::testing::{Records, answer_in_linux, records_in_linux};
use cm_proto::chat::{
    CannotSend, ChatItem, ChatItemsPage, ChatItemsQuery, ChatListQuery, ChatNeed, ChatOpened,
    ChatRef, ItemBody,
};
use cm_proto::{
    ApiError, ErrorCode, Event, InstancePatch, StartInstance, UpdateInstance, ViewerPlace, method,
};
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

/// The lines of a record of `count` messages of the person's, `m0` and on.
fn lines(cwd: &str, count: usize) -> String {
    (0..count)
        .map(|index| {
            let parent = (index > 0).then(|| uuid(index - 1));
            let line = json!({
                "type": "user", "uuid": uuid(index), "parentUuid": parent, "cwd": cwd,
                "timestamp": format!("2026-11-17T08:{:02}:00.000Z", index % 60),
                "message": {"role": "user", "content": format!("m{index}")}
            });
            format!("{line}\n")
        })
        .collect()
}

fn record(path: &Path, cwd: &str, count: usize) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, lines(cwd, count)).unwrap();
}

impl Chats {
    async fn start_linux(&self) {
        self.cli
            .call::<method::InstanceStart>(StartInstance {
                instance: self.instance.to_string(),
                wait: true,
            })
            .await
            .unwrap();
    }

    /// The account's Linux runs, with a record of `session` on its own disk alone.
    async fn recorded_in_linux(&self, session: &str, count: usize) {
        self.start_linux().await;
        let record = lines(&self.folder(), count);
        // Its newest bytes, which are all of it; then its last ones and what it gained: nothing.
        let end = record.len().saturating_sub(256);
        for (from, asked) in [(0, "-4194304".to_owned()), (end, end.to_string())] {
            let head = json!({"device": 1, "inode": 2, "bytes": record.len(), "modified": 3,
                "from": from, "length": record.len() - from});
            answer_in_linux(
                self.daemon.paths.data_dir(),
                self.instance,
                &[session, &asked],
                &format!("{head}\n{}", &record[from..]),
            )
            .unwrap();
        }
    }

    /// The page of `chat` before `cursor`.
    async fn older(&self, chat: &ChatRef, cursor: &str) -> Result<ChatItemsPage, ApiError> {
        self.older_by(chat, cursor, None).await
    }

    async fn older_by(
        &self,
        chat: &ChatRef,
        cursor: &str,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, ApiError> {
        self.app
            .call::<method::ChatItems>(ChatItemsQuery {
                chat: chat.clone(),
                cursor: cursor.to_owned(),
                limit,
            })
            .await
    }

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
async fn what_came_before_memory_is_found_however_much_was_recorded_since() {
    let chats = Chats::start().await;
    chats.recorded(10_100).await;
    let started = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": false}}))
        .await;
    let script = &started.script;
    script.lines([user("m20"), user_ref(&uuid(20), "m20")]);
    script.lines(turn("t20", "re 20"));
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let cursor = snapshot(&next(&mut watch).await).earlier.clone();
    let cursor = cursor.expect("what came before");
    let page = chats
        .older_by(&started.chat, &cursor, Some(5))
        .await
        .unwrap();
    let texts: Vec<&str> = page.items.iter().map(text).collect();
    assert_eq!(texts, ["m15", "m16", "m17", "m18", "m19"]);
    assert!(page.earlier.is_some());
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

/// The account's conversations are not synced: this computer has at best an older copy.
#[tokio::test]
async fn a_conversation_recorded_only_in_linux_has_its_past_a_page_away_too() {
    let chats = Chats::start().await;
    let folder = chats.folder();
    let project = chats.library().join(cm_conversations::project_key(&folder));
    record(&project.join(format!("{RESUMED}.jsonl")), &folder, 2);
    chats.recorded_in_linux(RESUMED, 5).await;
    let started = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": false}}))
        .await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let cursor = snapshot(&next(&mut watch).await).earlier.clone();
    let cursor = cursor.expect("the record's latest page");
    for time in ["first", "again"] {
        let page = chats.older(&started.chat, &cursor).await.unwrap();
        let texts: Vec<&str> = page.items.iter().map(text).collect();
        assert_eq!(texts, ["m0", "m1", "m2", "m3", "m4"], "{time}");
        assert_eq!(page.earlier, None);
    }
    chats.stop().await;
}

#[tokio::test]
async fn a_past_that_cannot_be_read_yet_is_said_and_comes_once_linux_answers() {
    let chats = Chats::start().await;
    let started = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": false}}))
        .await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let cursor = snapshot(&next(&mut watch).await).earlier.clone();
    let cursor = cursor.expect("a past, whether or not it can be read");
    let waits = chats.older(&started.chat, &cursor).await.unwrap_err();
    assert_eq!(waits.code, ErrorCode::InstanceNotRunning);
    assert!(waits.param("account").is_some());
    chats.recorded_in_linux(CLOSED, 1).await;
    let silent = chats.older(&started.chat, &cursor).await.unwrap_err();
    assert_eq!(silent.code, ErrorCode::GuestUnreachable);
    chats.recorded_in_linux(RESUMED, 3).await;
    let page = chats.older(&started.chat, &cursor).await.unwrap();
    let texts: Vec<&str> = page.items.iter().map(text).collect();
    assert_eq!(texts, ["m0", "m1", "m2"]);
    chats.stop().await;
}

/// Claude Code writes a fork's own record with its first message.
#[tokio::test]
async fn a_fork_nothing_was_said_in_has_the_past_it_was_made_from() {
    let chats = Chats::start().await;
    chats.recorded(3).await;
    let fork = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": true}}))
        .await;
    let mut watch = chats.watch(&fork.chat, "main", ViewerPlace::Tab).await;
    let cursor = snapshot(&next(&mut watch).await).earlier.clone();
    let page = chats
        .older(&fork.chat, &cursor.expect("its past"))
        .await
        .unwrap();
    let texts: Vec<&str> = page.items.iter().map(text).collect();
    assert_eq!(texts, ["m0", "m1", "m2"]);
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

/// A place in the record it was made from, given before the fork had its own, stays good.
#[tokio::test]
async fn a_fork_goes_on_back_from_where_it_was_read_before_it_had_a_record() {
    let chats = Chats::start().await;
    chats.recorded(4).await;
    let fork = chats
        .start_chat_with(json!({"resume": {"session": RESUMED, "isFork": true}}))
        .await;
    let mut watch = chats.watch(&fork.chat, "main", ViewerPlace::Tab).await;
    let cursor = snapshot(&next(&mut watch).await).earlier.clone();
    let cursor = cursor.expect("its past");
    let newest = chats.older_by(&fork.chat, &cursor, Some(2)).await.unwrap();
    let texts: Vec<&str> = newest.items.iter().map(text).collect();
    assert_eq!(texts, ["m2", "m3"]);
    let project = chats
        .library()
        .join(cm_conversations::project_key(&chats.folder()));
    record(&project.join(format!("{FORK}.jsonl")), &chats.folder(), 6);
    fork.script.line(event(
        json!({"kind": "turn_start", "turn": "f1", "session": FORK}),
    ));
    until(&mut watch, |item| {
        matches!(item, ChatWatchItem::Opened(ChatOpened::Snapshot(_)))
    })
    .await;
    let before = newest.earlier.expect("more of it");
    let older = chats
        .older_by(&chats.chat(FORK), &before, Some(2))
        .await
        .unwrap();
    let texts: Vec<&str> = older.items.iter().map(text).collect();
    assert_eq!(texts, ["m0", "m1"]);
    chats.stop().await;
}

/// While the account's own conversations are moved to this computer, one that is not there yet
/// may still come; once they all are, there is none.
#[tokio::test]
async fn a_record_that_may_be_on_its_way_here_is_waited_for() {
    let chats = Chats::start().await;
    chats.recorded(1).await;
    chats.start_linux().await;
    let missing = chats.chat(FORK);
    for (records, code) in [
        (Records::Moving, ErrorCode::GuestUnreachable),
        (Records::Joined, ErrorCode::NotFound),
    ] {
        records_in_linux(chats.daemon.paths.data_dir(), chats.instance, records).unwrap();
        let unread = chats
            .watch_after(&missing, "main", ViewerPlace::Preview, None)
            .await;
        assert!(matches!(unread, Err(error) if error.code == code));
    }
    chats.stop().await;
}

#[tokio::test]
async fn a_conversation_that_is_not_open_is_read_from_its_record_in_linux() {
    let chats = Chats::start().await;
    let closed = chats.chat(CLOSED);
    let stopped = chats
        .watch_after(&closed, "main", ViewerPlace::Preview, None)
        .await;
    assert!(matches!(stopped, Err(error) if error.code == ErrorCode::InstanceNotRunning));
    chats.recorded_in_linux(CLOSED, 3).await;
    let mut watch = chats.watch(&closed, "main", ViewerPlace::Preview).await;
    let opened = next(&mut watch).await;
    let texts: Vec<&str> = snapshot(&opened).items.iter().map(text).collect();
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
