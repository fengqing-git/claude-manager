//! What `chat.desktop` adds for the desktop alone: the CLI's version, what became of its
//! commands, a stop on its way, the waiting cards' inputs, and `/clear` while the conversation
//! that goes on has no name.

mod support;

use cm_chat::conversation::{Fact, Observation};
use cm_chat_proto::desktop::{DesktopOutcome, DesktopOutcomeAction, DesktopOutcomeResult};
use cm_chat_proto::limits::{MAX_DESKTOP_BYTES, encoded_len};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, NEXT_SESSION, chat_ref, event, ready, tool_end, tool_start, turn_start};

#[test]
fn says_the_clis_version_from_the_bridge_then_from_the_plugin() {
    let mut harness = Harness::new();
    assert_eq!(harness.conversation.chat_desktop().cli, None);
    harness.line(json!({ "type": "ready", "pluginDir": "/p", "rendezvous": "/r.json", "cli": "2.1.330 (Claude Code)", "marketplace": null }));
    assert_eq!(
        harness.conversation.chat_desktop().cli.as_deref(),
        Some("2.1.330 (Claude Code)")
    );
    harness.line(json!({ "type": "hello", "protocol": 2, "cli": "2.1.331", "model": null, "effort": null, "session": null, "plugin": null, "tier": null, "managed": null, "baseRef": null }));
    assert_eq!(
        harness.conversation.chat_desktop().cli.as_deref(),
        Some("2.1.331")
    );
}

fn outcomes(harness: &Harness) -> Vec<DesktopOutcome> {
    harness.conversation.chat_desktop().outcomes
}

#[test]
fn gives_the_outcomes_of_the_desktops_commands_with_the_clis_reasons() {
    let mut harness = Harness::started();
    assert!(
        harness
            .desktop_command("f1", json!({ "kind": "setFast", "isOn": true }))
            .is_ok()
    );
    assert!(outcomes(&harness).is_empty());
    harness.screen(Observation::FastRefused(
        "Fast mode requires usage credits. Add some at claude.ai.".to_owned(),
    ));
    assert_eq!(
        outcomes(&harness),
        [DesktopOutcome {
            key: "f1".to_owned(),
            action: DesktopOutcomeAction::SetFast,
            result: DesktopOutcomeResult::Failed,
            reason: Some("Fast mode requires usage credits.".to_owned()),
        }]
    );
    let desktop = harness.conversation.chat_desktop();
    assert_eq!(
        (desktop.modes.is_fast, desktop.modes.is_switching_fast),
        (None, false)
    );
    // A refusal drawn with no switch on its way changes nothing.
    harness.screen(Observation::FastRefused(
        "Fast mode is unavailable.".to_owned(),
    ));
    assert_eq!(outcomes(&harness).len(), 1);
}

#[test]
fn keeps_only_the_newest_outcomes() {
    let mut harness = Harness::started();
    for index in 0..20 {
        let key = format!("f{index}");
        assert!(
            harness
                .desktop_command(&key, json!({ "kind": "setFast", "isOn": true }))
                .is_ok()
        );
        harness.screen(Observation::FastRefused("Fast mode is off.".to_owned()));
    }
    let kept = outcomes(&harness);
    assert_eq!(kept.len(), cm_chat_proto::limits::DESKTOP_OUTCOMES);
    assert_eq!(kept.last().map(|outcome| outcome.key.as_str()), Some("f19"));
}

#[test]
fn marks_a_task_a_stop_is_on_its_way_for() {
    let mut harness = Harness::started();
    harness.lines(vec![
        tool_start(
            "b",
            "Bash",
            json!({ "command": "npm run build", "run_in_background": true }),
        ),
        tool_end("b", json!({ "task": { "id": "bash_7", "name": "build" } })),
    ]);
    let is_stopping = |harness: &Harness| harness.conversation.chat_desktop().tasks[0].is_stopping;
    assert!(!is_stopping(&harness));
    let revision = harness.conversation.desktop_revision();
    assert!(
        harness
            .desktop_command("x1", json!({ "kind": "stopTask", "task": "b" }))
            .is_ok()
    );
    assert!(is_stopping(&harness));
    assert_ne!(harness.conversation.desktop_revision(), revision);
    let request_id = harness.sent("stop_task")[0]["requestId"].clone();
    harness.line(event(json!({ "kind": "task_stop", "requestId": request_id, "task": "bash_7", "ok": true, "text": "" })));
    assert!(!is_stopping(&harness));
    assert_eq!(
        outcomes(&harness).pop().map(|outcome| outcome.result),
        Some(DesktopOutcomeResult::Done)
    );
}

fn edit_request(id: &str, new_string: &str) -> serde_json::Value {
    json!({ "type": "permission", "id": id, "kind": "permission", "tool": "Edit", "canRemember": true,
        "input": { "file_path": "/w/src/auth.rs", "old_string": "a", "new_string": new_string } })
}

#[test]
fn gives_the_desktop_what_a_waiting_permission_card_was_given() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    let revision = harness.conversation.desktop_revision();
    harness.line(edit_request("4", "b"));
    assert_ne!(harness.conversation.desktop_revision(), revision);
    let cards = harness.conversation.chat_desktop().cards;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].card, "request-4");
    assert!(cards[0].can_remember);
    assert_eq!(
        cards[0].input,
        Some(json!({ "file_path": "/w/src/auth.rs", "old_string": "a", "new_string": "b" }))
    );
    // The card item itself carries no input, for any viewer.
    let card = serde_json::to_value(&harness.items()[0]).expect("serializes");
    assert!(card["body"]["ask"].get("input").is_none(), "{card}");
    // A question or a plan is drawn from its card alone.
    harness.line(json!({ "type": "permission", "id": "5", "kind": "question", "tool": "AskUserQuestion",
        "input": { "questions": [{ "question": "Which?", "options": [{ "label": "A" }, { "label": "B" }] }] } }));
    assert_eq!(harness.conversation.chat_desktop().cards.len(), 1);
    harness.command(
        "k1",
        json!({ "kind": "answer", "card": "request-4", "answer": { "kind": "permission", "decision": "allow" } }),
    )
    .ok();
    assert!(harness.conversation.chat_desktop().cards.is_empty());
}

#[test]
fn bounds_the_waiting_cards_inputs_and_keeps_the_rest_of_the_desktop_within_its_limit() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    for index in 0..20 {
        harness.line(edit_request(&index.to_string(), &"x".repeat(30_000)));
    }
    let desktop = harness.conversation.chat_desktop();
    let cards = &desktop.cards;
    assert!(encoded_len(cards).expect("encodes") <= cm_chat_proto::limits::MAX_DESKTOP_CARD_BYTES);
    assert!(cards.iter().any(|card| card.input.is_some()));
    assert!(cards.len() < 20 || cards.iter().any(|card| card.input.is_none()));
    assert!(encoded_len(&desktop).expect("encodes") <= MAX_DESKTOP_BYTES);
    let first = cards[0].input.as_ref().expect("the oldest card's input");
    assert_eq!(
        first["new_string"].as_str().map(str::len),
        Some(cm_chat_proto::limits::MAX_TOOL_STRING_BYTES)
    );
}

#[test]
fn keeps_the_desktops_state_while_clear_waits_for_the_next_conversations_name() {
    let mut harness = Harness::started();
    harness.lines(vec![
        event(json!({ "kind": "usage", "cost": { "usd": 1.5 } })),
        tool_start(
            "b",
            "Bash",
            json!({ "command": "npm run build", "run_in_background": true }),
        ),
        tool_end("b", json!({ "task": { "id": "bash_7", "name": "build" } })),
        json!({ "type": "event", "event": { "kind": "plan", "items": [{ "content": "Fix", "status": "in_progress" }] } }),
        turn_start("t1"),
        support::turn_end("t1", "answer"),
    ]);
    let before = harness.conversation.chat_desktop();
    assert!(harness.conversation.has_unseen_end());
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    let during = harness.conversation.chat_desktop();
    assert!(during.is_clearing);
    assert_eq!(during.chat, before.chat);
    assert_eq!((&during.org, &during.usage), (&before.org, &before.usage));
    assert_eq!(during.cli, before.cli);
    assert_eq!(during.tasks.len(), 1);
    assert!(during.plan.is_empty());
    assert_eq!(during.usage.and_then(|usage| usage.cost_usd), Some(1.5));
    assert_eq!(harness.conversation.tasks().len(), 1);
    assert!(harness.conversation.desktop().usage.is_some());
    assert!(harness.conversation.has_unseen_end());
    harness.conversation.mark_seen();
    assert!(!harness.conversation.has_unseen_end());
    harness.line(event(
        json!({ "kind": "turn_start", "turn": "t2", "session": NEXT_SESSION }),
    ));
    let after = harness.conversation.chat_desktop();
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert!(!after.is_clearing);
    assert_eq!(after.chat, chat_ref(NEXT_SESSION));
    assert_eq!(after.tasks.len(), 1);
}

#[test]
fn says_what_a_created_worktree_started_from() {
    let created = |base_ref: Option<&str>, base, default_branch: Option<&str>| {
        let mut harness = Harness::new();
        harness.line(ready());
        harness.line(json!({ "type": "hello", "protocol": 2, "cli": "2.1.325", "model": null, "effort": null, "session": null, "plugin": null, "tier": null, "managed": null, "baseRef": base_ref }));
        harness.fact(Fact::StartedInWorktree {
            change: cm_chat_proto::WorktreeChange::Created,
            name: "fix-login".to_owned(),
            branch: Some("worktree-fix-login".to_owned()),
            base,
            default_branch: default_branch.map(str::to_owned),
        });
        harness.items()[0].body.clone()
    };
    use cm_chat_proto::desktop::DesktopWorktreeBase::{Fresh, Head};
    let base_of = |body: cm_chat_proto::ItemBody| match body {
        cm_chat_proto::ItemBody::Worktree {
            base,
            default_branch,
            ..
        } => (base, default_branch),
        other => panic!("not a worktree row: {other:?}"),
    };
    assert_eq!(
        base_of(created(None, Some(Fresh), Some("main"))),
        (Some(Fresh), Some("main".to_owned()))
    );
    // The session's own settings win over what the start asked.
    assert_eq!(
        base_of(created(Some("head"), Some(Fresh), None)),
        (Some(Head), None)
    );
    let mut opened = Harness::started();
    opened.fact(Fact::StartedInWorktree {
        change: cm_chat_proto::WorktreeChange::Opened,
        name: "fix-login".to_owned(),
        branch: None,
        base: Some(Fresh),
        default_branch: Some("main".to_owned()),
    });
    assert_eq!(
        base_of(opened.items()[0].body.clone()),
        (None, Some("main".to_owned()))
    );
}
