//! The mode, the model and the effort, and the switches that walk the CLI's own keys and
//! commands: `modeControl.ts`, `modelSwitch.ts`, `effortSwitch.ts`, `terminalConfirm.ts` and
//! `plan/planFollowUp.test.ts` of the desktop.

mod support;

use cm_chat::conversation::{
    CommandRefused, DialogOption, Input, Observation, Request, TerminalDialog,
};
use cm_chat_proto::{
    AttentionReason, CannotSend, ChatCommandResult, ChatNeed, ModelChoice, PermissionModeId,
    Switching, ViewerKind,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, assert_matches, event, permission, turn_start};

const SHIFT_TAB: &str = "\u{1b}[Z";

fn mode(harness: &Harness) -> Option<PermissionModeId> {
    harness.viewer().controls.and_then(|controls| controls.mode)
}

fn switching(harness: &Harness) -> Option<Switching> {
    harness
        .viewer()
        .controls
        .and_then(|controls| controls.switching)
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

fn set_mode(harness: &mut Harness, key: &str, mode: &str) -> cm_chat::conversation::CommandOutcome {
    harness.command(
        key,
        json!({ "kind": "setMode", "mode": mode, "confirmDangerous": mode == "bypass" }),
    )
}

#[test]
fn takes_the_mode_the_footer_shows() {
    let mut harness = Harness::started();
    assert_eq!(mode(&harness), Some(PermissionModeId::Default));
    footer(&mut harness, PermissionModeId::AcceptEdits);
    assert_eq!(mode(&harness), Some(PermissionModeId::AcceptEdits));
    harness.screen(Observation::Mode(None));
    assert_eq!(mode(&harness), Some(PermissionModeId::AcceptEdits));
}

/// Started without a mode, as a conversation taken up again: the CLI goes on in its own.
#[test]
fn a_mode_nobody_named_is_not_said_until_the_footer_shows_it() {
    for shown in [PermissionModeId::Auto, PermissionModeId::Default] {
        let mut config = support::config();
        config.mode = None;
        let mut harness = Harness::with(config);
        harness.lines(vec![support::ready(), support::hello()]);
        assert_eq!(mode(&harness), None);
        harness.screen(Observation::Mode(None));
        assert_eq!(mode(&harness), None);
        footer(&mut harness, shown);
        assert_eq!(mode(&harness), Some(shown));
        harness.screen(Observation::Mode(None));
        assert_eq!(mode(&harness), Some(shown), "known from then on");
    }
}

/// A walk that never read the footer leaves the mode as unknown as it was.
#[test]
fn a_switch_that_read_nothing_says_no_mode() {
    let mut config = support::config();
    config.mode = None;
    let mut harness = Harness::with(config);
    harness.lines(vec![support::ready(), support::hello()]);
    assert_eq!(
        set_mode(&mut harness, "k1", "plan").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        switching(&harness).and_then(|switching| switching.mode),
        Some(PermissionModeId::Plan)
    );
    harness.advance(5_000);
    assert_eq!(switching(&harness), None);
    assert_eq!((mode(&harness), presses(&harness)), (None, 0));
}

/// A status line of the person's may take the footer's place: the mode can be picked all the same.
#[test]
fn a_footer_that_never_shows_a_mode_is_taken_for_the_default() {
    let mut config = support::config();
    config.mode = None;
    let mut harness = Harness::with(config);
    harness.lines(vec![support::ready(), support::hello()]);
    harness.line(permission("p1"));
    harness.advance(15_000);
    assert_eq!(mode(&harness), None, "the card holds the footer's place");
    harness.line(json!({ "type": "permission_cancel", "id": "p1", "reason": "aborted" }));
    harness.advance(10_000);
    assert_eq!(mode(&harness), Some(PermissionModeId::Default));
    footer(&mut harness, PermissionModeId::Auto);
    assert_eq!(mode(&harness), Some(PermissionModeId::Auto));
}

#[test]
fn walks_the_clis_cycle_to_the_mode_asked_for() {
    let mut harness = Harness::started();
    footer(&mut harness, PermissionModeId::Default);
    assert_eq!(
        set_mode(&mut harness, "k1", "plan").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        switching(&harness).and_then(|switching| switching.mode),
        Some(PermissionModeId::Plan)
    );
    assert_eq!(presses(&harness), 1);
    footer(&mut harness, PermissionModeId::AcceptEdits);
    assert_eq!(presses(&harness), 2);
    footer(&mut harness, PermissionModeId::Plan);
    assert_eq!(
        (mode(&harness), switching(&harness), presses(&harness)),
        (Some(PermissionModeId::Plan), None, 2)
    );
}

#[test]
fn stops_walking_when_the_footer_stalls_or_cannot_be_read() {
    let mut stalled = Harness::started();
    footer(&mut stalled, PermissionModeId::Default);
    set_mode(&mut stalled, "k1", "auto").ok();
    stalled.advance(1500);
    assert_eq!(
        (mode(&stalled), switching(&stalled), presses(&stalled)),
        (Some(PermissionModeId::Default), None, 1)
    );
    let mut unread = Harness::started();
    set_mode(&mut unread, "k1", "auto").ok();
    unread.advance(1500);
    assert_eq!((presses(&unread), switching(&unread)), (0, None));
}

#[test]
fn begins_the_walk_once_a_footer_not_yet_read_shows() {
    let mut harness = Harness::started();
    assert_eq!(
        set_mode(&mut harness, "k1", "plan").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        (
            switching(&harness).and_then(|switching| switching.mode),
            presses(&harness)
        ),
        (Some(PermissionModeId::Plan), 0)
    );
    for shown in [
        PermissionModeId::Default,
        PermissionModeId::AcceptEdits,
        PermissionModeId::Plan,
    ] {
        footer(&mut harness, shown);
    }
    assert_eq!(
        (mode(&harness), switching(&harness), presses(&harness)),
        (Some(PermissionModeId::Plan), None, 2)
    );
}

#[test]
fn walks_on_to_the_newest_mode_asked_for() {
    let mut harness = Harness::started();
    footer(&mut harness, PermissionModeId::Default);
    set_mode(&mut harness, "k1", "acceptEdits").ok();
    // Asked again before the footer shows the first press.
    assert_eq!(
        set_mode(&mut harness, "k2", "plan").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(presses(&harness), 1);
    footer(&mut harness, PermissionModeId::AcceptEdits);
    footer(&mut harness, PermissionModeId::Plan);
    assert_eq!(
        (mode(&harness), switching(&harness), presses(&harness)),
        (Some(PermissionModeId::Plan), None, 2)
    );
    // All the way around, back to the mode the walk left.
    set_mode(&mut harness, "k3", "auto").ok();
    set_mode(&mut harness, "k4", "plan").ok();
    for shown in [
        PermissionModeId::Auto,
        PermissionModeId::Default,
        PermissionModeId::AcceptEdits,
        PermissionModeId::Plan,
    ] {
        footer(&mut harness, shown);
    }
    assert_eq!(
        (mode(&harness), switching(&harness), presses(&harness)),
        (Some(PermissionModeId::Plan), None, 6)
    );
}

#[test]
fn stops_where_the_cli_passes_over_the_mode_asked_for() {
    let mut harness = Harness::started();
    footer(&mut harness, PermissionModeId::Plan);
    set_mode(&mut harness, "k1", "auto").ok();
    // Without auto mode the CLI goes from plan mode straight to the default.
    footer(&mut harness, PermissionModeId::Default);
    assert_eq!(
        (mode(&harness), switching(&harness), presses(&harness)),
        (Some(PermissionModeId::Default), None, 1)
    );
}

#[test]
fn presses_no_key_while_claude_asks_something() {
    let attention = event(
        json!({ "kind": "attention", "reason": "permission", "message": "", "skipped": false }),
    );
    for asking in [permission("1"), attention] {
        let mut harness = Harness::started();
        footer(&mut harness, PermissionModeId::Default);
        harness.line(asking);
        let refused = set_mode(&mut harness, "k1", "acceptEdits");
        assert!(
            matches!(refused, Err(CommandRefused::Busy(CannotSend::InTerminal))),
            "{refused:?}"
        );
        assert_eq!(presses(&harness), 0);
    }
    // One that comes up in the middle of a walk ends it where it is.
    let mut walking = Harness::started();
    footer(&mut walking, PermissionModeId::Default);
    set_mode(&mut walking, "k1", "plan").ok();
    walking.line(permission("2"));
    footer(&mut walking, PermissionModeId::AcceptEdits);
    assert_eq!(
        (mode(&walking), switching(&walking), presses(&walking)),
        (Some(PermissionModeId::AcceptEdits), None, 1)
    );
}

#[test]
fn starts_claude_again_to_go_into_full_access_and_not_while_it_works() {
    let mut harness = Harness::started();
    assert!(set_mode(&mut harness, "k1", "bypass").is_ok());
    assert!(matches!(
        harness.requests.last(),
        Some(Request::Relaunch {
            mode: PermissionModeId::Bypass
        })
    ));
    harness.line(turn_start("t"));
    let busy = set_mode(&mut harness, "k2", "bypass");
    assert!(matches!(busy, Err(CommandRefused::Working)), "{busy:?}");
    let unconfirmed = harness.raw_command(
        ViewerKind::Desktop,
        "k3",
        json!({ "kind": "setMode", "mode": "bypass" }),
    );
    assert!(
        matches!(unconfirmed, Err(CommandRefused::Invalid(_))),
        "{unconfirmed:?}"
    );
}

fn answer_model(harness: &mut Harness, model: Option<&str>, is_cache_warm: bool) {
    let request_id = harness.sent("switch_model").last().expect("a switch")["requestId"].clone();
    harness.line(event(json!({ "kind": "model", "requestId": request_id, "model": model, "text": "", "isCacheWarm": is_cache_warm })));
}

#[test]
fn switches_the_model_and_settles_on_what_the_cli_names() {
    let mut harness = Harness::started();
    assert!(
        harness
            .command("k1", json!({ "kind": "setModel", "model": "opus" }))
            .is_ok()
    );
    assert_eq!(
        switching(&harness)
            .and_then(|switching| switching.model)
            .as_deref(),
        Some("opus")
    );
    let again = harness.command("k2", json!({ "kind": "setModel", "model": "sonnet" }));
    assert!(matches!(again, Err(CommandRefused::Switching)), "{again:?}");
    answer_model(&mut harness, Some("claude-opus-5-5"), true);
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!(
        (controls.model.as_deref(), controls.switching),
        (Some("claude-opus-5-5"), None)
    );
    assert_eq!(harness.conversation.picked_model(), Some("opus"));
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "model_reread", "params": { "detail": "opus" } } }),
    );
}

#[test]
fn takes_a_model_named_otherwise_for_a_refusal_and_waits_no_longer_than_its_answer() {
    let mut refused = Harness::started();
    refused
        .command("k1", json!({ "kind": "setModel", "model": "opus" }))
        .ok();
    answer_model(&mut refused, Some("claude-sonnet-5-5"), false);
    assert_eq!(refused.conversation.picked_model(), None);
    assert!(refused.items().is_empty());
    let mut silent = Harness::started();
    silent
        .command("k1", json!({ "kind": "setModel", "model": "opus" }))
        .ok();
    silent.advance(30_000);
    assert_eq!(switching(&silent), None);
    let mut typed = Harness::started();
    typed.line(event(
        json!({ "kind": "model", "requestId": null, "model": "claude-haiku-5-5", "text": "" }),
    ));
    assert_eq!(
        typed
            .viewer()
            .controls
            .and_then(|controls| controls.model)
            .as_deref(),
        Some("claude-haiku-5-5")
    );
}

/// `default`, `best` and `opusplan` may stand for the model that runs already.
#[test]
fn takes_the_clis_word_for_a_name_it_took_though_the_same_model_goes_on() {
    let refusal = "API error: 404 model opusplan not found · model not changed";
    for (says, picked) in [
        ("Set model to `Opus Plan Mode`", Some("opusplan")),
        (refusal, Some("opus")),
        ("", Some("opus")),
    ] {
        let mut harness = Harness::started();
        for (asked, says) in [("opus", ""), ("opusplan", says)] {
            let taken = harness.command(asked, json!({ "kind": "setModel", "model": asked }));
            assert!(taken.is_ok(), "{asked}: {taken:?}");
            let sent = harness.sent("switch_model").pop().expect("a switch");
            let answer = json!({
                "kind": "model", "requestId": sent["requestId"], "model": "claude-opus-5-5",
                "text": says, "isCacheWarm": asked != "opus",
            });
            harness.line(event(answer));
        }
        assert_eq!(harness.conversation.picked_model(), picked, "{says}");
        assert_eq!(switching(&harness), None, "{says}");
        assert!(
            harness.items().is_empty(),
            "{says}: the cache is still good"
        );
    }
}

/// `/model` without a name opens the CLI's menu.
#[test]
fn refuses_a_blank_model_at_once() {
    let mut harness = Harness::started();
    for model in ["", "  "] {
        let refused = harness.raw_command(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "setModel", "model": model }),
        );
        assert!(
            matches!(refused, Err(CommandRefused::Invalid(_))),
            "{refused:?}"
        );
    }
    assert!(harness.sent("switch_model").is_empty());
    assert_eq!(switching(&harness), None);
}

#[test]
fn switches_nothing_while_a_turn_runs() {
    let mut harness = Harness::started();
    harness.line(turn_start("t"));
    for action in [
        json!({ "kind": "setModel", "model": "opus" }),
        json!({ "kind": "setEffort", "level": "low" }),
    ] {
        let refused = harness.command("k", action);
        assert!(
            matches!(refused, Err(CommandRefused::Working)),
            "{refused:?}"
        );
    }
    let unknown = harness.command("k2", json!({ "kind": "setEffort", "level": "ultra" }));
    assert!(
        matches!(unknown, Err(CommandRefused::NotOffered)),
        "{unknown:?}"
    );
}

fn effort_dialog(level: &str, first: &str) -> TerminalDialog {
    TerminalDialog {
        title: "Change effort level?".to_owned(),
        options: vec![
            DialogOption {
                number: 1,
                text: format!("{first} {level}"),
            },
            DialogOption {
                number: 2,
                text: "No, go back".to_owned(),
            },
        ],
    }
}

fn answer_effort(harness: &mut Harness, level: Value) {
    let request_id = harness.sent("switch_effort").last().expect("a switch")["requestId"].clone();
    harness.line(event(
        json!({ "kind": "effort", "requestId": request_id, "level": level, "text": "" }),
    ));
}

#[test]
fn answers_the_clis_confirmation_of_exactly_this_change_of_effort() {
    let mut harness = Harness::started();
    harness
        .command("k1", json!({ "kind": "setEffort", "level": "low" }))
        .ok();
    harness.screen(Observation::Dialog(Some(effort_dialog(
        "low",
        "Yes, switch to",
    ))));
    assert_eq!(harness.typed(), ["1"]);
    harness.screen(Observation::Dialog(None));
    answer_effort(&mut harness, json!("low"));
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!(
        (controls.effort.as_deref(), controls.switching),
        (Some("low"), None)
    );
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "code": "effort_reread", "params": { "detail": "low" } } }),
    );
}

#[test]
fn leaves_a_dialog_worded_otherwise_or_open_before_the_switch_to_the_computer() {
    let mut harness = Harness::started();
    harness
        .command("k1", json!({ "kind": "setEffort", "level": "low" }))
        .ok();
    harness.screen(Observation::Dialog(Some(effort_dialog(
        "low",
        "Sure, go to",
    ))));
    assert!(harness.typed().is_empty());
    let status = harness.viewer().status.expect("a status");
    assert_eq!(
        status.need,
        Some(ChatNeed::Terminal {
            reason: AttentionReason::Dialog,
            is_expired: false,
            prompt: None,
        })
    );
    harness.screen(Observation::Dialog(None));
    assert_eq!(harness.viewer().status.and_then(|status| status.need), None);
    let mut earlier = Harness::started();
    earlier.screen(Observation::Dialog(Some(effort_dialog(
        "low",
        "Yes, switch to",
    ))));
    earlier
        .command("k1", json!({ "kind": "setEffort", "level": "low" }))
        .ok();
    earlier.screen(Observation::Dialog(Some(effort_dialog(
        "low",
        "Yes, switch to",
    ))));
    assert!(earlier.typed().is_empty());
    earlier.screen(Observation::Dialog(None));
    earlier.screen(Observation::Dialog(Some(effort_dialog(
        "low",
        "Yes, switch to",
    ))));
    assert_eq!(earlier.typed(), ["1"]);
}

#[test]
fn takes_auto_for_an_effort_left_to_the_model() {
    let mut harness = Harness::started();
    harness
        .command("k1", json!({ "kind": "setEffort", "level": "high" }))
        .ok();
    answer_effort(&mut harness, json!("auto"));
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!((controls.effort, controls.switching), (None, None));
}

#[test]
fn offers_the_models_the_plugin_names_where_the_accounts_are_not_known() {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "models", "options": ["opus", "haiku"] }),
    ));
    let models = harness.viewer().controls.expect("controls").models;
    let choice = |id: &str, label: &str| ModelChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        ..ModelChoice::default()
    };
    assert_eq!(models, [choice("opus", "opus"), choice("haiku", "haiku")]);
    let accounts = vec![choice("fable", "Fable 5.2")];
    harness.input(Input::Models(accounts.clone()));
    assert_eq!(
        harness.viewer().controls.expect("controls").models,
        accounts
    );
}

#[test]
fn says_the_cli_moved_its_model_and_effort_at_each_request() {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "step", "model": "claude-opus-5-5", "effort": "xhigh" }),
    ));
    let controls = harness.viewer().controls.expect("controls");
    assert_eq!(
        (controls.model.as_deref(), controls.effort.as_deref()),
        (Some("claude-opus-5-5"), Some("xhigh"))
    );
    assert!(harness.items().is_empty());
}

#[test]
fn switches_nothing_before_the_plugin_says_hello() {
    let mut harness = Harness::new();
    for action in [
        json!({ "kind": "setModel", "model": "opus" }),
        json!({ "kind": "setEffort", "level": "low" }),
        json!({ "kind": "setMode", "mode": "plan" }),
    ] {
        let refused = harness.command("k", action);
        assert!(
            matches!(refused, Err(CommandRefused::NotReady)),
            "{refused:?}"
        );
    }
    assert!(harness.requests.is_empty());
}
