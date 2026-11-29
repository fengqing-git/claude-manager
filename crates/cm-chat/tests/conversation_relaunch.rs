//! Going into full access and out of it starts `claude` again on the same conversation: its log
//! goes on, what is sent meanwhile waits, and the new `claude`'s `hello` carries on in the mode
//! asked for (`stage2.md`, `Relaunch`).

mod support;

use cm_chat::conversation::{CommandRefused, Fact, Request};
use cm_chat_proto::{ChatCommandResult, ChatEndReason, ChatEventBody, PermissionModeId};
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

#[test]
fn ends_the_conversation_when_the_new_claude_never_says_hello() {
    let mut harness = Harness::started();
    bypass(&mut harness, "k1").ok();
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.advance(180_000);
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
    config.mode = PermissionModeId::Bypass;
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
