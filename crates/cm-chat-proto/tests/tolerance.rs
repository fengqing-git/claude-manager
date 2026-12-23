//! What the daemon sends reads on an older viewer: unknown kinds become `Unknown` and keep what
//! is around them; unknown fields are left aside.

mod common;

use cm_chat_proto::{
    CardAnswer, CardAsk, CardState, ChatCommandResult, ChatControls, ChatEvent, ChatEventBatch,
    ChatEventBody, ChatItem, ChatNeed, ChatOpened, ChatStatus, ConversationState, ItemBody,
    PermissionModeId, ToolCategory, ToolDetail, ViewerKind,
};
use common::{AT, chat_json};
use serde_json::{Value, json};

fn read<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("reads")
}

#[test]
fn reads_an_event_of_an_unknown_kind_and_keeps_its_seq() {
    let event: ChatEvent =
        read(json!({ "seq": 9, "at": AT, "body": { "kind": "reactionAdded", "emoji": "+1" } }));
    assert_eq!(event.seq, 9);
    assert_eq!(event.body, ChatEventBody::Unknown);
}

#[test]
fn reads_an_event_whose_known_body_it_cannot_read() {
    // A field changed type, which only a new major version may do: the seq still counts.
    let event: ChatEvent =
        read(json!({ "seq": 10, "at": AT, "body": { "kind": "textAppended", "id": 3 } }));
    assert_eq!(event.seq, 10);
    assert_eq!(event.body, ChatEventBody::Unknown);
}

#[test]
fn keeps_one_bad_event_from_failing_its_batch() {
    let batch: ChatEventBatch = read(json!({
        "chat": chat_json(),
        "epoch": "e",
        "next": 3,
        "events": [
            { "seq": 1, "at": AT, "body": { "kind": "somethingNew" } },
            { "seq": 2, "at": AT, "body": { "kind": "textAppended", "id": "a", "text": "b" } },
        ],
    }));
    let seqs: Vec<u64> = batch.events.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, [1, 2]);
    assert_eq!(batch.events[0].body, ChatEventBody::Unknown);
}

#[test]
fn reads_an_item_of_an_unknown_kind_with_its_fallback() {
    let item: ChatItem = read(json!({
        "id": "poll-1",
        "order": 4,
        "at": AT,
        "fallback": "Claude asked for a vote.",
        "body": { "kind": "poll", "choices": ["a", "b"] },
    }));
    assert_eq!(item.id, "poll-1");
    assert_eq!(item.fallback.as_deref(), Some("Claude asked for a vote."));
    assert_eq!(item.body, ItemBody::Unknown);
}

#[test]
fn reads_new_kinds_inside_known_items() {
    let item: ChatItem = read(json!({
        "id": "request-1",
        "order": 4,
        "at": AT,
        "body": {
            "kind": "card",
            "ask": { "kind": "vote", "choices": 3 },
            "state": { "state": "answered", "answer": { "kind": "vote", "choice": 1 }, "by": "watch", "at": AT },
        },
    }));
    let ItemBody::Card(card) = item.body else {
        panic!("a card")
    };
    assert_eq!(card.ask, CardAsk::Unknown);
    assert_eq!(
        card.state,
        CardState::Answered {
            answer: CardAnswer::Unknown,
            by: ViewerKind::Unknown,
            at: common::at(),
            viewer: None,
            label: None,
        }
    );
    let state: CardState = read(json!({ "state": "escalated", "to": "admin" }));
    assert_eq!(state, CardState::Unknown);
}

#[test]
fn reads_new_tool_categories_details_and_fields() {
    let item: ChatItem = read(json!({
        "id": "t",
        "order": 1,
        "at": AT,
        "body": {
            "kind": "tool",
            "call": "c",
            "name": "Teleport",
            "category": "teleport",
            "group": "c",
            "state": "running",
            "detail": { "kind": "hologram", "frames": 3 },
            "glow": true,
        },
    }));
    let ItemBody::Tool(call) = item.body else {
        panic!("a tool call")
    };
    assert_eq!(call.category, ToolCategory::Unknown);
    assert_eq!(call.detail, Some(ToolDetail::Unknown));
}

#[test]
fn reads_new_states_needs_and_modes() {
    let status: ChatStatus = read(json!({
        "state": "sleeping",
        "need": { "kind": "payment", "amount": 3 },
        "isLive": true,
        "cannotSend": "onTheMoon",
        "cannotResume": "tooFarAway",
        "cannotStart": "noElectricity",
        "mood": "calm",
    }));
    assert_eq!(status.state, ConversationState::Unknown);
    assert_eq!(status.need, Some(ChatNeed::Unknown));
    // A reason it does not know still says it cannot send.
    assert_eq!(status.cannot_send, Some(cm_chat_proto::CannotSend::Unknown));
    assert_eq!(
        status.cannot_resume,
        Some(cm_chat_proto::CannotResume::Unknown),
        "nor can it be taken up again"
    );
    assert_eq!(
        status.cannot_start,
        Some(cm_chat_proto::CannotStart::Unknown),
        "something kept it from starting"
    );
    let controls: ChatControls =
        read(json!({ "mode": "dontAsk", "modes": ["default", "dontAsk"] }));
    assert_eq!(controls.mode, Some(PermissionModeId::Unknown));
    assert_eq!(
        controls.modes,
        [PermissionModeId::Default, PermissionModeId::Unknown]
    );
}

#[test]
fn reads_new_answers_to_open_and_to_commands() {
    let opened: ChatOpened = read(json!({ "kind": "redirect", "to": "elsewhere" }));
    assert_eq!(opened, ChatOpened::Unknown);
    let result: ChatCommandResult = read(json!({ "outcome": "deferred", "until": AT }));
    assert_eq!(result, ChatCommandResult::Unknown);
}

#[test]
fn still_refuses_an_event_without_its_number() {
    let missing =
        serde_json::from_value::<ChatEvent>(json!({ "at": AT, "body": { "kind": "stop" } }));
    assert!(missing.is_err());
}

#[test]
fn reads_who_answered_from_a_newer_daemon() {
    let state: CardState = read(json!({
        "state": "answered",
        "answer": { "kind": "permission", "decision": "deny" },
        "by": "watch",
        "at": AT,
        "viewer": { "id": "v-1", "name": "Zoe's Watch", "avatar": "x" },
    }));
    let CardState::Answered { by, viewer, .. } = state else {
        panic!("answered")
    };
    assert_eq!(by, ViewerKind::Unknown);
    assert_eq!(viewer.map(|viewer| viewer.id).as_deref(), Some("v-1"));
}

#[test]
fn reads_an_answer_to_a_command_it_does_not_know() {
    let result: ChatCommandResult =
        read(json!({ "outcome": "scheduled", "at": "2026-11-22T08:00:00Z" }));
    assert_eq!(result, ChatCommandResult::Unknown);
}
