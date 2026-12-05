//! An approved plan goes on in the mode the person chose, switched with the CLI's own keys once
//! the plan's call ended well (`plan/planFollowUp.test.ts` of the desktop).

mod support;

use cm_chat::conversation::{CommandRefused, Observation};
use cm_chat_proto::PermissionModeId;
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, assert_matches, event, tool_end, tool_start, turn_start};

const SHIFT_TAB: &str = "\u{1b}[Z";

fn mode(harness: &Harness) -> Option<PermissionModeId> {
    harness.viewer().controls.and_then(|controls| controls.mode)
}

fn presses(harness: &Harness) -> usize {
    harness
        .typed()
        .iter()
        .filter(|typed| *typed == SHIFT_TAB)
        .count()
}

fn footer(harness: &mut Harness, mode: PermissionModeId) {
    harness.screen(Observation::Mode(Some(mode)));
}

/// Claude asks to leave plan mode with a plan, from inside its `ExitPlanMode` call.
fn ask_plan() -> Harness {
    let mut harness = Harness::started();
    footer(&mut harness, PermissionModeId::Plan);
    harness.lines(vec![
        turn_start("t1"),
        tool_start("exit-1", "ExitPlanMode", json!({ "plan": "1. a" })),
        json!({ "type": "permission", "id": "7", "kind": "plan", "tool": "ExitPlanMode", "input": { "plan": "1. a" } }),
    ]);
    harness
}

fn approve(harness: &mut Harness, then: &str) {
    let answer = json!({ "kind": "answer", "card": "request-7", "answer": { "kind": "plan", "decision": { "kind": "approve", "then": then } } });
    assert!(harness.command("approve", answer).is_ok());
}

#[test]
fn approves_a_plan_and_switches_to_the_chosen_mode_once_its_call_ended_well() {
    let mut harness = ask_plan();
    approve(&mut harness, "acceptEdits");
    assert_eq!(
        harness.sent("answer"),
        [json!({
            "type": "answer", "id": "7", "decision": "allow",
            "label": r#"{"kind":"plan","decision":{"kind":"approve","then":"acceptEdits"}}"#,
        })]
    );
    harness.advance(500);
    assert_eq!(presses(&harness), 0);
    // The CLI leaves plan mode as the call ends.
    footer(&mut harness, PermissionModeId::Default);
    harness.line(tool_end("exit-1", json!({})));
    assert_eq!(presses(&harness), 1);
    // The plan's own switch is not turned elsewhere meanwhile.
    let asked = harness.command("k", json!({ "kind": "setMode", "mode": "plan" }));
    assert!(matches!(asked, Err(CommandRefused::Switching)), "{asked:?}");
    footer(&mut harness, PermissionModeId::AcceptEdits);
    assert_eq!(mode(&harness), Some(PermissionModeId::AcceptEdits));
    assert!(!harness.kinds().contains(&"notice"));
}

#[test]
fn switches_nothing_when_the_hooks_beneath_overruled_the_approval_or_the_plan_call_failed() {
    let mut overruled = ask_plan();
    approve(&mut overruled, "auto");
    overruled.lines(vec![
        event(json!({ "kind": "permission_settled", "id": "7", "outcome": "denied", "reason": "policy" })),
        tool_end("exit-1", json!({ "isError": true })),
    ]);
    overruled.advance(20_000);
    assert_eq!(presses(&overruled), 0);
    assert!(!overruled.kinds().contains(&"notice"));
    let mut failed = ask_plan();
    approve(&mut failed, "auto");
    failed.line(tool_end("exit-1", json!({ "isError": true })));
    failed.advance(20_000);
    assert_eq!(presses(&failed), 0);
    assert!(!failed.kinds().contains(&"notice"));
}

#[test]
fn says_so_when_the_mode_after_a_plan_could_not_be_switched() {
    let mut harness = ask_plan();
    approve(&mut harness, "auto");
    harness.screen(Observation::Mode(None));
    harness.line(tool_end("exit-1", json!({})));
    harness.advance(5000);
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "plan_mode_failed", "params": { "detail": "auto" } } }),
    );
}

#[test]
fn gives_up_on_the_mode_after_a_plan_after_15_s_and_presses_no_key_once_it_has() {
    let mut harness = ask_plan();
    approve(&mut harness, "auto");
    harness.advance(15_000);
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "plan_mode_failed" } }),
    );
    footer(&mut harness, PermissionModeId::Default);
    harness.line(tool_end("exit-1", json!({})));
    harness.advance(5000);
    assert_eq!(presses(&harness), 0);
}
