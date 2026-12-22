//! Going into full access and out of it starts `claude` again on the same conversation: its log
//! goes on, what is sent meanwhile waits, and the new `claude`'s `hello` carries on in the mode
//! asked for (`stage2.md`, `Relaunch`). A relaunch that fails goes back to the mode before.

mod support;

use cm_chat::conversation::{CommandRefused, Fact, Request};
use cm_chat_proto::{ChatCommandResult, ChatEndReason, ChatEventBody, ItemBody, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::Harness;

fn bypass(harness: &mut Harness, key: &str) -> cm_chat::conversation::CommandOutcome {
    harness.command(
        key,
        json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }),
    )
}

fn mode(harness: &Harness) -> Option<PermissionModeId> {
    harness.viewer().controls.and_then(|controls| controls.mode)
}

#[test]
fn goes_on_in_the_new_claude_and_sends_what_waited() {
    let mut harness = Harness::started();
    assert_eq!(
        bypass(&mut harness, "k1").ok(),
        Some(ChatCommandResult::Done)
    );
    assert!(matches!(
        harness.requests.last(),
        Some(Request::Relaunch {
            mode: PermissionModeId::Bypass
        })
    ));
    let again = bypass(&mut harness, "k2");
    assert!(matches!(again, Err(CommandRefused::Switching)), "{again:?}");
    assert_eq!(
        harness.send("k3", "after").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(
        !harness.conversation.is_ended(),
        "the old claude ended as asked"
    );
    harness.line(support::hello());
    assert_eq!(mode(&harness), Some(PermissionModeId::Bypass));
    assert_eq!(harness.sent("fill_prompt").len(), 1, "what waited goes");
    assert!(harness.viewer().end.is_none());
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert!(
        harness.conversation.is_ended(),
        "the new one's exit is the end"
    );
}

#[test]
fn takes_the_new_hello_before_the_old_exit_and_waits_for_that_exit_a_moment_only() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.line(support::hello());
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert!(!harness.conversation.is_ended());
    let mut unheard = Harness::started();
    bypass(&mut unheard, "k1").ok();
    unheard.line(support::hello());
    unheard.advance(10_000);
    unheard.fact(Fact::ProgramExited { is_failure: false });
    assert!(unheard.conversation.is_ended());
}

fn relaunches(harness: &Harness) -> Vec<PermissionModeId> {
    harness
        .requests
        .iter()
        .filter_map(|request| match request {
            Request::Relaunch { mode } => Some(*mode),
            _ => None,
        })
        .collect()
}

fn notices(harness: &Harness, code: &str) -> Vec<String> {
    harness
        .viewer()
        .ordered()
        .into_iter()
        .filter_map(|item| match &item.body {
            ItemBody::Notice { code: said, params } if said == code => {
                Some(params.get("detail").cloned().unwrap_or_default())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn the_old_claudes_exit_hands_over_and_viewers_see_the_switch_until_hello() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    assert!(harness.conversation.is_relaunching());
    let switching = |harness: &Harness| {
        harness
            .viewer()
            .controls
            .and_then(|controls| controls.switching)
            .and_then(|switching| switching.mode)
    };
    assert_eq!(switching(&harness), Some(PermissionModeId::Bypass));
    assert_eq!(mode(&harness), Some(PermissionModeId::Default), "not yet");
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(
        !harness.conversation.is_ended(),
        "the old generation's exit"
    );
    assert!(harness.viewer().end.is_none());
    assert_eq!(switching(&harness), Some(PermissionModeId::Bypass));
    harness.line(support::hello());
    assert_eq!(switching(&harness), None);
    assert_eq!(mode(&harness), Some(PermissionModeId::Bypass));
    assert!(!harness.conversation.is_relaunching());
}

#[test]
fn a_new_claude_that_ends_before_its_hello_starts_again_in_the_mode_it_had() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.send("k2", "meanwhile").ok();
    harness.fact(Fact::ProgramExited { is_failure: true });
    // The new one could not start, or ended before its plugin said anything.
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(!harness.conversation.is_ended(), "it goes back instead");
    assert_eq!(
        relaunches(&harness),
        [PermissionModeId::Bypass, PermissionModeId::Default]
    );
    assert_eq!(notices(&harness, "mode_switch_failed"), ["bypass"]);
    let again = bypass(&mut harness, "k3");
    assert!(matches!(again, Err(CommandRefused::Switching)), "{again:?}");
    harness.line(support::hello());
    assert_eq!(mode(&harness), Some(PermissionModeId::Default));
    assert_eq!(harness.sent("fill_prompt").len(), 1, "what waited goes");
    assert!(harness.viewer().end.is_none());
}

#[test]
fn a_new_claude_that_never_says_hello_is_ended_and_the_mode_before_comes_back() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.fact(Fact::ProgramExited { is_failure: true });
    harness.advance(60_000);
    assert!(!harness.conversation.is_ended());
    assert_eq!(
        relaunches(&harness),
        [PermissionModeId::Bypass, PermissionModeId::Default],
        "the stuck one is ended first, by the next relaunch"
    );
    // The stuck `claude` ends: that exit is the fallback's to take.
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(!harness.conversation.is_ended());
    harness.line(support::hello());
    assert_eq!(mode(&harness), Some(PermissionModeId::Default));
    assert_eq!(notices(&harness, "mode_switch_failed"), ["bypass"]);
    // Back where it was, the person may try again.
    assert_eq!(
        bypass(&mut harness, "k2").ok(),
        Some(ChatCommandResult::Done)
    );
}

#[test]
fn ends_the_conversation_only_when_going_back_fails_too() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.fact(Fact::ProgramExited { is_failure: true });
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(!harness.conversation.is_ended());
    harness.advance(60_000);
    assert!(harness.conversation.is_ended());
    assert!(matches!(
        harness.viewer().end,
        Some(ChatEventBody::Ended {
            reason: ChatEndReason::Failed
        })
    ));
    assert!(matches!(
        harness.requests.last(),
        Some(Request::CloseBridge)
    ));
}

#[test]
fn leaves_full_access_the_same_way() {
    let mut config = support::config();
    config.mode = Some(PermissionModeId::Bypass);
    let mut harness = Harness::with(config);
    harness.lines(vec![support::ready(), support::hello()]);
    harness
        .command("k1", json!({ "kind": "setMode", "mode": "default" }))
        .ok();
    assert!(matches!(
        harness.requests.last(),
        Some(Request::Relaunch {
            mode: PermissionModeId::Default
        })
    ));
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.line(support::hello());
    assert_eq!(mode(&harness), Some(PermissionModeId::Default));
    harness
        .command("k2", json!({ "kind": "setMode", "mode": "plan" }))
        .ok();
    assert!(
        !harness.requests.iter().any(|request| matches!(
            request,
            Request::Relaunch {
                mode: PermissionModeId::Plan
            }
        )),
        "a plain switch from now on"
    );
}
