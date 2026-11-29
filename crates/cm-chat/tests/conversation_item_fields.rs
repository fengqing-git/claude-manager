//! What the items, the status and the controls now carry for the desktop not to fall back: a
//! message's id in the session file, a turn's cost, when calls and thinking ended, the model as
//! it was picked, the CLI's own list of models, and whether a turn's end went unseen. Each holds
//! for a viewer that opens later from a snapshot as for one that watched it happen.

mod support;

use cm_chat::conversation::Config;
use cm_chat_proto::{
    Capability, ChatEventBody, ChatItem, ChatOpened, ItemBody, OpenChat, ToolState, Usd,
};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{
    Harness, START_MS, at, event, text, tool_end, tool_start, turn_end, turn_start, user,
};

fn snapshot_items(harness: &mut Harness) -> Vec<ChatItem> {
    let request = OpenChat {
        chat: harness.conversation.chat().clone(),
        epoch: None,
        after: None,
    };
    match harness.conversation.open(at(harness.now), &request).0 {
        ChatOpened::Snapshot(snapshot) => snapshot.items,
        other => panic!("not a snapshot: {other:?}"),
    }
}

const REF: &str = "00000000-0000-4000-8000-000000000042";

fn reference_of(item: &ChatItem) -> Option<&str> {
    match &item.body {
        ItemBody::User { reference, .. } => reference.as_deref(),
        _ => None,
    }
}

#[test]
fn tells_a_messages_id_in_the_session_file_to_the_desktop_alone() {
    let mut harness = Harness::started();
    harness.line(user("fix the login"));
    assert_eq!(reference_of(&harness.items()[0]), None);
    harness.line(event(
        json!({ "kind": "user_ref", "ref": REF, "text": "fix the login" }),
    ));
    let changed = harness.events.last().expect("an event");
    let ChatEventBody::ItemChanged { item } = &changed.body else {
        panic!("not a change: {changed:?}");
    };
    assert_eq!(reference_of(item), Some(REF));
    assert_eq!(
        serde_json::to_value(item).expect("serializes")["body"]["ref"],
        REF
    );
    let shown = snapshot_items(&mut harness);
    assert_eq!(reference_of(&shown[0]), Some(REF));
    // A viewer without `terminal` gets the message without it.
    let mut phone = shown[0].clone();
    phone.redact_for(Capability::V1);
    assert_eq!(reference_of(&phone), None);
    let mut desktop = shown[0].clone();
    let granted = [Capability::V1, Capability::DESKTOP].concat();
    desktop.redact_for(&granted);
    assert_eq!(reference_of(&desktop), Some(REF));
    assert_eq!(harness.conversation.reference_of(&shown[0].id), Some(REF));
}

#[test]
fn tells_what_a_turn_cost_when_the_cli_said() {
    let cost = |raw: serde_json::Value| {
        let mut harness = Harness::started();
        harness.line(turn_start("t"));
        let mut end = json!({ "kind": "turn_end", "turn": "t", "reason": "answer", "detail": "" });
        if let (Some(end), Some(raw)) = (end.as_object_mut(), raw.as_object()) {
            end.extend(raw.clone());
        }
        harness.line(event(end));
        let mut shown = snapshot_items(&mut harness);
        match shown.pop().map(|item| item.body) {
            Some(ItemBody::TurnEnd { cost_usd, .. }) => cost_usd,
            other => panic!("not a turn's end: {other:?}"),
        }
    };
    assert_eq!(cost(json!({ "costUsd": 0.0421 })), Some(Usd(0.0421)));
    assert_eq!(cost(json!({ "costUsd": -1 })), None);
    assert_eq!(cost(json!({})), None);
}

fn ended_at(item: &ChatItem) -> Option<i64> {
    match &item.body {
        ItemBody::Tool(call) => call.ended_at.map(|at| at.as_millisecond()),
        ItemBody::Thinking { ended_at, .. } => ended_at.map(|at| at.as_millisecond()),
        _ => None,
    }
}

#[test]
fn tells_when_a_call_ended_also_to_a_viewer_that_came_later() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        tool_start("a", "Read", json!({ "file_path": "/w/a.rs" })),
    ]);
    assert_eq!(ended_at(&harness.items()[0]), None);
    harness.advance(1_500);
    harness.line(tool_end("a", json!({ "text": "fn main() {}" })));
    harness.line(tool_start("b", "Bash", json!({ "command": "make" })));
    harness.advance(500);
    harness.line(turn_end("t", "aborted"));
    let shown = snapshot_items(&mut harness);
    let call = |id: &str| shown.iter().find(|item| item.id == id).expect("the call");
    assert_eq!(ended_at(call("a")), Some(START_MS + 1_500));
    assert_eq!(call("a").at.as_millisecond(), START_MS);
    assert_eq!(ended_at(call("b")), Some(START_MS + 2_000));
    assert!(matches!(&call("b").body, ItemBody::Tool(tool) if tool.state == ToolState::Stopped));
}

#[test]
fn tells_when_thinking_ended() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    let think =
        |text: &str| event(json!({ "kind": "thinking", "turn": "t", "block": "0", "text": text }));
    harness.line(think("Let me "));
    harness.advance(2_000);
    harness.line(think("see."));
    let streaming = harness.items().remove(0);
    assert_eq!(ended_at(&streaming), None);
    harness.advance(3_000);
    harness.line(text("t", "1", "Done."));
    let shown = snapshot_items(&mut harness);
    assert_eq!(shown[0].at.as_millisecond(), START_MS);
    assert_eq!(ended_at(&shown[0]), Some(START_MS + 2_000));
    assert!(matches!(
        &shown[0].body,
        ItemBody::Thinking {
            is_streaming: false,
            ..
        }
    ));
}

#[test]
fn tells_when_a_subagents_call_ended() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start("call", "Agent", json!({})),
        event(json!({ "kind": "agent_start", "tool": "call", "agent": "a1", "description": "Count", "type": "Explore", "isBackground": false })),
        event(json!({ "kind": "tool_start", "id": "n1", "tool": "Bash", "input": {}, "agent": "a1" })),
    ]);
    harness.advance(700);
    harness.line(tool_end("n1", json!({ "text": "ok", "agent": "a1" })));
    let task = harness.conversation.chat_desktop().tasks.remove(0);
    let step = &task.steps[0];
    assert_eq!(step.started_at.as_millisecond(), START_MS);
    assert_eq!(
        step.ended_at.map(|at| at.as_millisecond()),
        Some(START_MS + 700)
    );
}

#[test]
fn tells_the_model_as_it_was_picked_and_the_clis_own_list() {
    let mut config: Config = support::config();
    config.model = Some("opus[1m]".to_owned());
    let mut harness = Harness::with(config);
    harness.lines(vec![support::ready(), support::hello()]);
    harness.line(event(
        json!({ "kind": "models", "options": ["opus", "sonnet"] }),
    ));
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!(controls.picked_model.as_deref(), Some("opus[1m]"));
    assert_eq!(controls.model_options, ["opus", "sonnet"]);
    // A switch the view did not ask for leaves the CLI's choice.
    harness.line(event(
        json!({ "kind": "model", "requestId": null, "model": "claude-sonnet-5-5", "text": "" }),
    ));
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!(controls.picked_model, None);
    assert_eq!(controls.model_options, ["opus", "sonnet"]);
}

fn is_unseen(harness: &Harness) -> bool {
    harness.viewer().status.expect("a status").is_unseen
}

#[test]
fn tells_every_viewer_that_a_turns_end_went_unseen_and_when_it_was_seen() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), turn_end("t", "answer")]);
    assert!(is_unseen(&harness));
    let effects = harness.conversation.seen(at(harness.now));
    assert!(effects.events.iter().any(|event| matches!(
        &event.body,
        ChatEventBody::StatusChanged { status } if !status.is_unseen
    )));
    harness.events.extend(effects.events);
    assert!(!is_unseen(&harness));
    assert!(!harness.conversation.has_unseen_end());
    let quiet = harness.conversation.seen(at(harness.now));
    assert!(quiet.events.is_empty());
    harness.lines(vec![turn_start("t2"), turn_end("t2", "answer")]);
    assert!(is_unseen(&harness));
    // Marked without a word, the status says so with what comes next.
    harness.conversation.mark_seen();
    assert!(is_unseen(&harness));
    harness.line(event(json!({ "kind": "suggestion", "text": "more" })));
    assert!(!is_unseen(&harness));
}
