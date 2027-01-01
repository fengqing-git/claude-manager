//! Going into full access and out of it starts `claude` again on the same conversation: its log
//! goes on, what is sent meanwhile waits, and the new `claude`'s `hello` carries on in the mode
//! asked for (`stage2.md`, `Relaunch`). A relaunch that fails goes back to the mode before.

mod support;

use cm_chat::conversation::{CommandRefused, Fact, Input, Observation, Request};
use cm_chat_proto::{ChatCommandResult, ChatEndReason, ChatEventBody, ItemBody, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{Harness, NEXT_SESSION, SESSION, chat_ref, event};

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
fn goes_back_to_the_mode_it_was_in_rather_than_the_one_it_started_in() {
    use PermissionModeId::{AcceptEdits, Bypass, Default, DontAsk};
    // Full access that only the account's settings gave is what could not be started.
    for (was, back) in [
        (AcceptEdits, AcceptEdits),
        (DontAsk, DontAsk),
        (Bypass, Default),
    ] {
        let mut harness = Harness::started();
        harness.screen(Observation::Mode(Some(was)));
        assert_eq!(mode(&harness), Some(was));
        bypass(&mut harness, "k1").ok();
        harness.fact(Fact::ProgramExited { is_failure: true });
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert_eq!(relaunches(&harness), [Bypass, back], "{was:?}");
        harness.line(support::hello());
        assert_eq!(mode(&harness), Some(back), "{was:?}");
    }
}

/// How long a new `claude` has to say `hello`.
const HELLO_WAIT: i64 = 300_000;

/// On a computer that is very busy, starting takes minutes: neither the switch nor the way back is
/// given up for it.
#[test]
fn a_new_claude_that_is_slow_to_start_is_waited_for() {
    let slow = 240_000;
    for goes_back in [false, true] {
        let mut full_access = Harness::started();
        bypass(&mut full_access, "k1").ok();
        let mut signs_in = Harness::started();
        signs_in.input(Input::Restart);
        for mut harness in [full_access, signs_in] {
            harness.send("k2", "meanwhile").ok();
            harness.fact(Fact::ProgramExited { is_failure: true });
            if goes_back {
                harness.fact(Fact::ProgramExited { is_failure: true });
            }
            let asked = relaunches(&harness);
            let rows = harness.items().len();
            harness.advance(slow);
            assert!(!harness.conversation.is_ended());
            assert!(harness.conversation.is_relaunching());
            assert_eq!(relaunches(&harness), asked, "none is started in its place");
            harness.line(support::hello());
            assert_eq!(mode(&harness), asked.last().copied());
            assert_eq!(harness.items().len(), rows, "nothing went wrong to tell of");
            assert_eq!(harness.sent("fill_prompt").len(), 1, "what waited goes");
            harness.advance(2 * HELLO_WAIT);
            assert!(!harness.conversation.is_ended());
            assert_eq!(relaunches(&harness), asked);
        }
    }
}

/// The long wait is only for one that runs: an exit is taken at once, on the way back too.
#[test]
fn a_new_claude_that_ends_costs_no_wait() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    let began = harness.now;
    for _ in 0..3 {
        assert!(!harness.conversation.is_ended());
        harness.fact(Fact::ProgramExited { is_failure: true });
    }
    assert!(harness.conversation.is_ended());
    assert_eq!(harness.now, began);
}

#[test]
fn a_new_claude_that_never_says_hello_is_ended_and_the_mode_before_comes_back() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.fact(Fact::ProgramExited { is_failure: true });
    harness.advance(HELLO_WAIT);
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
    harness.advance(HELLO_WAIT);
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

/// The daemon says whether the new `claude` waits for its account's conversations.
fn awaits_records(harness: &mut Harness, is_waiting: bool) {
    harness.fact(Fact::AwaitsRecords { is_waiting });
}

#[test]
fn the_new_claudes_time_begins_once_the_records_are_in_place() {
    let mut full_access = Harness::started();
    assert_eq!(full_access.conversation.relaunch_awaits_records(), None);
    bypass(&mut full_access, "k1").ok();
    let mut signs_in = Harness::started();
    signs_in.input(Input::Restart);
    for mut harness in [full_access, signs_in] {
        let asked = relaunches(&harness);
        harness.fact(Fact::ProgramExited { is_failure: true });
        let waits = |harness: &Harness| harness.conversation.relaunch_awaits_records();
        assert_eq!(waits(&harness), Some(false));
        awaits_records(&mut harness, true);
        assert_eq!(waits(&harness), Some(true));
        harness.advance(90_000);
        awaits_records(&mut harness, false);
        harness.advance(HELLO_WAIT - 1);
        assert_eq!(relaunches(&harness), asked, "its time is not over");
        harness.line(support::hello());
        assert_eq!(waits(&harness), None);
        assert_eq!(mode(&harness), asked.first().copied());
        // Nothing of the wait is left.
        harness.advance(700_000);
        assert!(!harness.conversation.is_ended());
        assert_eq!(relaunches(&harness), asked);
        for code in ["mode_switch_failed", "engine_switch_failed"] {
            assert!(notices(&harness, code).is_empty(), "{code}");
        }
    }
}

#[test]
fn no_hello_in_its_time_fails_it_whether_or_not_it_waited_before() {
    for has_waited in [false, true] {
        let mut harness = Harness::started();
        bypass(&mut harness, "k1").ok();
        harness.fact(Fact::ProgramExited { is_failure: true });
        if has_waited {
            awaits_records(&mut harness, true);
            harness.advance(90_000);
            awaits_records(&mut harness, false);
        }
        harness.advance(HELLO_WAIT - 1);
        let failed = notices(&harness, "mode_switch_failed");
        assert!(failed.is_empty(), "{has_waited}");
        harness.advance(1);
        let failed = notices(&harness, "mode_switch_failed");
        assert_eq!(failed, ["bypass"], "{has_waited}");
        assert_eq!(
            relaunches(&harness),
            [PermissionModeId::Bypass, PermissionModeId::Default],
            "{has_waited}"
        );
    }
}

#[test]
fn going_back_waits_for_the_records_as_well() {
    let failed_as_it_waited = || {
        let mut harness = Harness::started();
        bypass(&mut harness, "k1").ok();
        harness.fact(Fact::ProgramExited { is_failure: true });
        awaits_records(&mut harness, true);
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert_eq!(notices(&harness, "mode_switch_failed"), ["bypass"]);
        harness
    };
    let mut harness = failed_as_it_waited();
    awaits_records(&mut harness, true);
    harness.advance(90_000);
    awaits_records(&mut harness, false);
    assert!(harness.viewer().end.is_none());
    harness.line(support::hello());
    assert_eq!(mode(&harness), Some(PermissionModeId::Default));

    // Whatever the failed one waited for, it has only its time where it does not wait.
    let mut stuck = failed_as_it_waited();
    stuck.advance(HELLO_WAIT);
    assert!(stuck.conversation.is_ended());
}

#[test]
fn records_that_never_come_fail_it_after_ten_minutes() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.fact(Fact::ProgramExited { is_failure: true });
    awaits_records(&mut harness, true);
    harness.advance(300_000);
    // Said once more, it is no new wait.
    awaits_records(&mut harness, true);
    harness.advance(299_999);
    assert_eq!(relaunches(&harness), [PermissionModeId::Bypass]);
    harness.advance(1);
    assert_eq!(notices(&harness, "mode_switch_failed"), ["bypass"]);
    // The one going back ends it first, and waits for the same.
    harness.fact(Fact::ProgramExited { is_failure: true });
    awaits_records(&mut harness, true);
    harness.advance(599_999);
    assert!(!harness.conversation.is_ended());
    harness.advance(1);
    assert!(matches!(
        harness.viewer().end,
        Some(ChatEventBody::Ended {
            reason: ChatEndReason::Failed
        })
    ));
    // An ended conversation waits for nothing any more.
    awaits_records(&mut harness, false);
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

/// `/clear` ran and nothing was said since: the conversation that goes on has no name yet.
fn cleared() -> Harness {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    assert!(harness.conversation.is_clearing());
    assert!(bypass(&mut harness, "k1").is_ok());
    assert!(harness.conversation.is_relaunching());
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert!(!harness.conversation.is_ended(), "it ended as asked");
    harness
}

#[test]
fn right_after_clear_the_new_claude_names_the_conversation_that_goes_on() {
    let mut harness = cleared();
    awaits_records(&mut harness, true);
    assert_eq!(harness.conversation.relaunch_awaits_records(), Some(true));
    let mut hello = support::hello();
    hello["session"] = json!(NEXT_SESSION);
    harness.line(hello);
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert_eq!(mode(&harness), Some(PermissionModeId::Bypass));
    let (before, _) = harness.cleared.pop().expect("the one that was cleared");
    assert_eq!(before.chat(), &chat_ref(SESSION));
}

#[test]
fn right_after_clear_the_conversation_ends_once_no_claude_starts_again() {
    let mut harness = cleared();
    harness.send("k2", "still here").ok();
    harness.advance(HELLO_WAIT);
    assert!(!harness.conversation.is_ended(), "it goes back first");
    harness.advance(HELLO_WAIT);
    assert!(harness.conversation.is_ended());
    assert!(!harness.conversation.is_clearing());
    assert_eq!(harness.conversation.chat(), &chat_ref(SESSION));
    assert_eq!(harness.viewer().queue.len(), 1);
}
