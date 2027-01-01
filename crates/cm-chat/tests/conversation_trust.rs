//! In a folder it was never in, the CLI asks in its terminal whether to trust it, and whether to
//! work with an API key it was never told of, before its plugin runs: for as long as it does, the
//! conversation needs the person there.

mod support;

use cm_chat::conversation::{Fact, Observation, Request};
use cm_chat_proto::{AttentionReason, ChatNeed, ConversationState, TerminalOption, TerminalPrompt};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::state;
use support::{Harness, hello, ready};

fn asked() -> TerminalPrompt {
    TerminalPrompt {
        title: "Is this a project you created or one you trust?".to_owned(),
        options: vec![TerminalOption {
            number: 1,
            text: "Yes, I trust this folder".to_owned(),
            is_selected: true,
        }],
    }
}

fn need(harness: &Harness) -> Option<ChatNeed> {
    harness.viewer().status.and_then(|status| status.need)
}

#[test]
fn it_needs_the_person_for_as_long_as_the_question_shows() {
    let mut harness = Harness::new();
    harness.line(ready());
    harness.send("k1", "check the login").ok();
    assert_eq!(need(&harness), None);
    harness.screen(Observation::Trust(Some(asked())));
    assert_eq!(state(&harness), ConversationState::NeedsAnswer);
    assert_eq!(
        need(&harness),
        Some(ChatNeed::Terminal {
            reason: AttentionReason::Dialog,
            is_expired: false,
            prompt: Some(asked()),
        })
    );
    assert_eq!(harness.conversation.trust_asked(), Some(&asked()));

    harness.screen(Observation::Trust(None));
    assert_eq!(need(&harness), None);
    assert_ne!(state(&harness), ConversationState::NeedsAnswer);
}

/// Its plugin runs only once the question was answered: what a late look still saw is old.
#[test]
fn its_plugin_up_is_the_end_of_the_question() {
    let mut harness = Harness::new();
    harness.line(ready());
    harness.screen(Observation::Trust(Some(asked())));
    harness.line(hello());
    assert_eq!(need(&harness), None);
    harness.screen(Observation::Trust(Some(asked())));
    assert_eq!(need(&harness), None);
    assert_eq!(harness.conversation.trust_asked(), None);
}

#[test]
fn one_that_ended_at_the_question_needs_nobody() {
    let mut harness = Harness::new();
    harness.line(ready());
    harness.screen(Observation::Trust(Some(asked())));
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert_eq!(need(&harness), None);
    assert_ne!(state(&harness), ConversationState::NeedsAnswer);
}

/// It asks again as `claude` starts anew on the conversation, which the person may leave for as long
/// as they like: only once they answered does its time go on, all of it.
#[test]
fn started_again_it_waits_there_for_the_person_and_not_for_its_time() {
    let its_time = 300_000;
    let mut harness = Harness::started();
    let full_access = json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true });
    harness.command("k1", full_access).ok();
    harness.fact(Fact::ProgramExited { is_failure: true });
    harness.advance(its_time - 1);
    harness.screen(Observation::Trust(Some(asked())));
    assert_eq!(state(&harness), ConversationState::NeedsAnswer);
    harness.advance(10 * its_time);
    harness.screen(Observation::Trust(Some(asked())));
    assert_eq!(harness.conversation.trust_asked(), Some(&asked()));
    assert!(harness.conversation.is_relaunching());

    harness.screen(Observation::Trust(None));
    assert_eq!(need(&harness), None);
    harness.advance(its_time - 1);
    assert_eq!(relaunches(&harness), 1, "it has all its time again");
    harness.advance(1);
    assert_eq!(relaunches(&harness), 2, "and no more: the way back");

    harness.screen(Observation::Trust(Some(asked())));
    harness.line(hello());
    assert_eq!(need(&harness), None);
    harness.advance(10 * its_time);
    assert!(!harness.conversation.is_ended());
}

fn relaunches(harness: &Harness) -> usize {
    let asked = |request: &&Request| matches!(request, Request::Relaunch { .. });
    harness.requests.iter().filter(asked).count()
}
