//! The log every viewer reads: repeated lines and commands change nothing, a late joiner's
//! snapshot and the events after it say what the whole log says, and the bounds hold.

mod support;

use cm_chat::conversation::{CommandRefused, Fact, Input};
use cm_chat_proto::limits::{
    KEPT_EVENT_BYTES, KEPT_EVENTS, KEPT_ITEMS, MAX_EVENT_BYTES, MAX_PAGE_BYTES, MAX_SEND_CHARS,
    SNAPSHOT_ITEMS, encoded_len,
};
use cm_chat_proto::{ChatCommandResult, ChatEventBody, ChatOpened, ItemBody, OpenChat, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{
    Harness, NEXT_SESSION, chat_ref, event, permission, text, tool_end, tool_start, turn_end,
    turn_start, user,
};

fn conversation_lines() -> Vec<Value> {
    vec![
        user("look"),
        turn_start("t"),
        text("t", "0", "Let me "),
        text("t", "0", "look."),
        tool_start("a", "Read", json!({ "file_path": "/w/a.rs" })),
        permission("1"),
        json!({ "type": "permission_cancel", "id": "1" }),
        tool_end("a", json!({ "text": "fn main() {}" })),
        event(json!({ "kind": "tokens", "output": 12 })),
        turn_end("t", "answer"),
    ]
}

fn open(harness: &mut Harness, epoch: Option<&str>, after: Option<u64>) -> ChatOpened {
    let now = support::at(harness.now);
    let request = OpenChat {
        chat: harness.conversation.chat().clone(),
        epoch: epoch.map(str::to_owned),
        after,
    };
    let (opened, effects) = harness.conversation.open(now, &request);
    harness.events.extend(effects.events);
    opened
}

#[test]
fn changes_nothing_when_the_same_bridge_lines_come_again() {
    let mut harness = Harness::started();
    let start = harness.line;
    harness.lines(conversation_lines());
    let seen = harness.viewer().seen();
    let events = harness.events.len();
    let requests = harness.requests.len();
    for (offset, line) in conversation_lines().into_iter().enumerate() {
        harness.replay(start + 1 + offset as u64, &line);
    }
    harness.replay(1, &support::ready());
    harness.replay(2, &support::hello());
    assert_eq!(
        (harness.events.len(), harness.requests.len()),
        (events, requests)
    );
    assert_eq!(harness.viewer().seen(), seen);
}

#[test]
fn answers_a_repeated_key_with_its_first_result_and_does_nothing_again() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    assert_eq!(
        harness.send("k1", "once").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    let events = harness.events.len();
    assert_eq!(
        harness.send("k1", "once").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    assert_eq!(harness.events.len(), events);
    assert_eq!(harness.viewer().queue.len(), 1);
    harness.line(permission("2"));
    let allow = json!({ "kind": "answer", "card": "request-2", "answer": { "kind": "permission", "decision": "allow" } });
    assert!(harness.command("k2", allow.clone()).is_ok());
    assert_eq!(
        harness.command("k2", allow.clone()).ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(harness.sent("answer").len(), 1);
    let other = harness.command("k3", allow);
    assert!(
        matches!(other, Ok(ChatCommandResult::AlreadyAnswered { .. })),
        "{other:?}"
    );
}

#[test]
fn forgets_a_key_after_an_hour_or_past_the_newest_1024() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    harness.send("k1", "once").ok();
    let entry = harness.viewer().queue[0].id.clone();
    harness
        .command("drop", json!({ "kind": "unqueue", "entry": entry }))
        .ok();
    harness.advance(3_600_001);
    assert_eq!(
        harness.send("k1", "once").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    assert_eq!(harness.viewer().queue.len(), 1);
    let mut crowded = Harness::started();
    crowded.line(turn_start("t"));
    crowded.send("k1", "once").ok();
    for index in 0..1024 {
        crowded
            .command(&format!("stop-{index}"), json!({ "kind": "stop" }))
            .ok();
    }
    crowded.send("k1", "once").ok();
    assert_eq!(crowded.viewer().queue.len(), 2);
}

#[test]
fn checks_what_a_viewer_sends_before_anything_changes() {
    let mut harness = Harness::started();
    let events = harness.events.len();
    let cases = vec![
        json!({ "kind": "send", "text": "x".repeat(MAX_SEND_CHARS + 1) }),
        json!({ "kind": "send", "text": "bell\u{7}" }),
        json!({ "kind": "send", "text": "   " }),
        json!({ "kind": "setMode", "mode": "bypass" }),
        json!({ "kind": "answer", "card": "request-1", "answer": { "kind": "permission", "decision": "deny", "note": "n".repeat(2001) } }),
    ];
    for action in cases {
        let refused = harness.raw_command(ViewerKind::Phone, "k1", action.clone());
        assert!(
            matches!(refused, Err(CommandRefused::Invalid(_))),
            "{action}: {refused:?}"
        );
    }
    let bad_key = harness.raw_command(ViewerKind::Phone, "not a key!", json!({ "kind": "stop" }));
    assert!(
        matches!(bad_key, Err(CommandRefused::Invalid(_))),
        "{bad_key:?}"
    );
    let images = harness.raw_command(
        ViewerKind::Desktop,
        "k2",
        json!({ "kind": "send", "text": "x", "images": ["unresolved"] }),
    );
    assert!(
        matches!(images, Err(CommandRefused::Invalid(_))),
        "{images:?}"
    );
    assert_eq!(harness.events.len(), events);
    assert!(harness.requests.is_empty());
}

#[test]
fn refuses_a_command_for_another_conversation() {
    let mut harness = Harness::started();
    let command = serde_json::from_value(
        json!({ "chat": chat_ref(NEXT_SESSION), "key": "k1", "action": { "kind": "stop" } }),
    )
    .expect("a command");
    harness.input(Input::Command(cm_chat::conversation::ViewerCommand {
        viewer: support::viewer_of(ViewerKind::Desktop),
        kind: ViewerKind::Desktop,
        is_persons: true,
        capabilities: Vec::new(),
        command,
        images: Vec::new(),
        checked: None,
    }));
    assert!(matches!(
        harness.replies.pop(),
        Some(Err(CommandRefused::OtherChat))
    ));
}

#[test]
fn opens_with_the_events_after_a_seq_while_the_log_has_them_and_a_snapshot_otherwise() {
    let mut harness = Harness::started();
    harness.lines(conversation_lines());
    let epoch = harness.conversation.log().epoch().to_owned();
    let ChatOpened::Events {
        events,
        next,
        has_later,
    } = open(&mut harness, Some(&epoch), Some(3))
    else {
        panic!("not events");
    };
    assert_eq!(
        (events.first().map(|event| event.seq), next, has_later),
        (Some(4), harness.conversation.log().next(), false)
    );
    assert!(matches!(
        open(&mut harness, Some("old"), Some(3)),
        ChatOpened::Snapshot(_)
    ));
    assert!(matches!(
        open(&mut harness, Some(&epoch), None),
        ChatOpened::Snapshot(_)
    ));
    assert!(matches!(
        open(&mut harness, Some(&epoch), Some(10_000)),
        ChatOpened::Snapshot(_)
    ));
}

#[test]
fn snapshots_the_newest_items_and_every_card_still_waiting() {
    let mut harness = Harness::started();
    harness.line(permission("1"));
    for index in 0..300 {
        harness.line(user(&format!("m{index}")));
    }
    let ChatOpened::Snapshot(snapshot) = open(&mut harness, None, None) else {
        panic!("not a snapshot");
    };
    assert_eq!(snapshot.items.len(), SNAPSHOT_ITEMS + 1);
    assert_eq!(snapshot.items[0].id, "request-1");
    assert!(snapshot.earlier.is_some());
    let page = harness
        .conversation
        .items_before(&cm_chat_proto::ChatItemsQuery {
            chat: harness.conversation.chat().clone(),
            cursor: snapshot.earlier.clone().expect("a cursor"),
            limit: Some(50),
        });
    assert_eq!(page.items.len(), 50);
    assert!(matches!(&page.items[49].body, ItemBody::User { text, .. } if text == "m99"));
}

#[test]
fn goes_on_as_a_new_conversation_after_clear() {
    let mut harness = Harness::started();
    harness.lines(vec![
        user("before"),
        turn_start("t"),
        turn_end("t", "answer"),
        turn_start("t2"),
    ]);
    harness.send("k1", "waits").ok();
    harness.line(turn_end("t2", "answer"));
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    // Until the CLI names the new session, what is sent goes to the conversation that follows.
    harness.line(user("after"));
    assert!(harness.cleared.is_empty());
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t3", "session": NEXT_SESSION }),
    ));
    let (ended, events) = harness.cleared.pop().expect("a cleared conversation");
    assert!(ended.is_ended());
    assert_eq!(
        events.last().map(|event| event.body.clone()),
        Some(ChatEventBody::Cleared {
            next: chat_ref(NEXT_SESSION)
        })
    );
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert_eq!(harness.events[0].seq, 1);
    assert_eq!(harness.kinds(), ["user"]);
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.state, cm_chat_proto::ConversationState::Replying);
}

#[test]
fn goes_on_as_a_new_conversation_when_hello_names_another_session() {
    let mut harness = Harness::new();
    harness.line(support::ready());
    let mut forked = support::hello();
    forked["session"] = json!(NEXT_SESSION);
    harness.line(forked);
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert_eq!(harness.cleared.len(), 1);
}

#[test]
fn ends_once_when_its_processes_end() {
    let mut harness = Harness::started();
    harness.fact(Fact::ProgramExited { is_failure: true });
    harness.fact(Fact::BridgeExited);
    let ends = harness
        .events
        .iter()
        .filter(|event| matches!(event.body, ChatEventBody::Ended { .. }))
        .count();
    assert_eq!(ends, 1);
    let status = harness.viewer().status.expect("a status");
    assert_eq!(
        (status.state, status.is_live),
        (cm_chat_proto::ConversationState::Failed, false)
    );
}

#[test]
fn keeps_its_bounds_under_a_flood() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    let piece = "y".repeat(1024);
    for _ in 0..3000 {
        harness.line(text("t", "0", &piece));
        harness.flush();
    }
    let output = "z".repeat(100 * 1024);
    for index in 0..250 {
        let id = format!("c{index}");
        harness.line(tool_start(
            &id,
            "Bash",
            json!({ "command": "x".repeat(40_000) }),
        ));
        harness.line(tool_end(&id, json!({ "text": output, "detail": { "kind": "bash", "stdout": "o".repeat(60_000), "stderr": "", "interrupted": false } })));
    }
    for index in 0..2100 {
        harness.line(user(&index.to_string()));
    }
    for index in 0..30 {
        harness.line(json!({ "type": "permission", "id": format!("p{index}"), "kind": "question", "tool": "AskUserQuestion",
            "input": { "questions": (0..40).map(|n| json!({ "question": "q".repeat(16_000), "options": [{ "label": format!("a{n}") }, { "label": "b" }] })).collect::<Vec<_>>() } }));
    }
    let log = harness.conversation.log();
    assert!(
        log.len() <= KEPT_EVENTS && log.bytes() <= KEPT_EVENT_BYTES,
        "{} events, {} bytes",
        log.len(),
        log.bytes()
    );
    assert!(harness.conversation.item_count() <= KEPT_ITEMS + 100);
    for event in &harness.events {
        assert!(
            encoded_len(event).expect("measures") <= MAX_EVENT_BYTES,
            "event {}",
            event.seq
        );
    }
    let ChatOpened::Snapshot(snapshot) = open(&mut harness, None, None) else {
        panic!("not a snapshot");
    };
    assert!(encoded_len(&snapshot).expect("measures") <= MAX_PAGE_BYTES + 30 * MAX_EVENT_BYTES);
    assert!(harness.conversation.tasks().len() <= 400);
}

#[test]
fn keeps_the_details_of_the_newest_200_calls_only_and_the_bytes_of_the_newest_20_images() {
    let mut harness = Harness::started();
    let bash = json!({ "kind": "bash", "stdout": "ok", "stderr": "", "interrupted": false });
    let image = json!({ "kind": "image", "mediaType": "image/png", "data": "AAAA", "bytes": 3 });
    for index in 0..230 {
        let id = format!("t{index}");
        let detail = if index % 2 == 0 { &image } else { &bash };
        harness.line(tool_start(&id, "Bash", json!({})));
        harness.line(tool_end(&id, json!({ "detail": detail })));
    }
    let details: Vec<Option<cm_chat_proto::ToolDetail>> = harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::Tool(call) => Some(call.detail),
            _ => None,
        })
        .collect();
    assert_eq!(
        details.iter().filter(|detail| detail.is_some()).count(),
        200
    );
    assert!(details[29].is_none() && details[30].is_some());
    let with_data: Vec<usize> = details
        .iter()
        .enumerate()
        .filter(|(_, detail)| {
            matches!(
                detail,
                Some(cm_chat_proto::ToolDetail::Image { data: Some(_), .. })
            )
        })
        .map(|(index, _)| index)
        .collect();
    assert_eq!((with_data.len(), with_data.first()), (20, Some(&190)));
    assert!(matches!(
        &details[188],
        Some(cm_chat_proto::ToolDetail::Image { data: None, .. })
    ));
}

#[test]
fn carries_what_still_waits_into_the_conversation_after_clear() {
    let mut harness = Harness::started();
    harness.send("k1", "held").ok();
    let request_id = harness.sent("fill_prompt")[0]["requestId"].clone();
    harness.line(event(json!({ "kind": "prompt_filled", "requestId": request_id, "isFilled": false, "refusal": "draft" })));
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t", "session": NEXT_SESSION }),
    ));
    let queue = harness.viewer().queue;
    assert_eq!(
        queue
            .iter()
            .map(|entry| (entry.text.as_str(), entry.is_failed))
            .collect::<Vec<_>>(),
        [("held", true)]
    );
}

#[test]
fn ended_before_anything_is_said_after_clear_it_is_left_and_keeps_what_waits() {
    for fact in [
        Fact::ProgramExited { is_failure: false },
        Fact::BridgeExited,
        Fact::AccountStopping,
    ] {
        let mut harness = Harness::started();
        harness.line(turn_start("t"));
        harness.send("k1", "waits").ok();
        assert!(!harness.conversation.is_cleared());
        harness.line(event(
            json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
        ));
        assert!(harness.conversation.is_cleared());

        harness.fact(fact.clone());
        assert!(harness.conversation.is_ended(), "{fact:?}");
        assert_eq!(harness.conversation.chat(), &chat_ref(support::SESSION));
        assert!(harness.conversation.is_cleared(), "{fact:?}");
        let waiting = harness.conversation.waiting();
        let texts: Vec<_> = waiting.iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(texts, ["waits"], "{fact:?}");
        assert_eq!(harness.viewer().queue.len(), 1, "viewers see it wait too");
    }
}

#[test]
fn what_is_said_after_clear_is_the_next_conversations() {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    assert!(harness.conversation.is_cleared());
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t", "session": NEXT_SESSION }),
    ));
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert!(!harness.conversation.is_cleared());
}
