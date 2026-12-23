//! What became of a message by the key it went under, which a viewer asks whose connection
//! dropped before the answer.

mod support;

use cm_chat::conversation::{Fact, SendState};
use cm_chat_proto::ChatCommandResult;
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::{entered, filled, queue_texts, queued};
use support::{Harness, at, event, turn_end, turn_start, user};

fn state_of(harness: &mut Harness, key: &str) -> SendState {
    let now = at(harness.now);
    harness.conversation.send_state(now, key)
}

fn take_back(harness: &mut Harness, entry: &str) {
    let action = json!({ "kind": "unqueue", "entry": entry, "isBackToBox": true });
    let taken = harness.command(&format!("take-{entry}"), action);
    assert!(
        matches!(taken, Ok(ChatCommandResult::Withdrawn { .. })),
        "{taken:?}"
    );
}

/// The box holds a draft of the person's: `hello` waits for them in the queue.
fn held_for_the_person() -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", "hello").ok();
    filled(&mut harness, Some("draft"));
    harness
}

fn cleared() -> serde_json::Value {
    event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }))
}

#[test]
fn waits_until_it_goes_in() {
    let mut harness = Harness::started();
    assert_eq!(state_of(&mut harness, "k1"), SendState::Unknown);
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    assert_eq!(state_of(&mut harness, "k1"), SendState::Waiting);
    harness.line(turn_end("t1", "answer"));
    // Going into the box, then entered, then on the record: nothing the queue lists.
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
    filled(&mut harness, None);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
    harness.lines(vec![
        user("one"),
        turn_start("t2"),
        turn_end("t2", "answer"),
    ]);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
    assert_eq!(state_of(&mut harness, "k2"), SendState::Unknown);
}

#[test]
fn a_command_is_taken_though_it_shows_nowhere() {
    let mut harness = Harness::started();
    harness.send("k1", "/config").ok();
    filled(&mut harness, None);
    harness.advance(60_000);
    assert!(harness.items().is_empty());
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
}

#[test]
fn one_that_waits_for_the_person_waits() {
    let mut harness = held_for_the_person();
    assert_eq!(state_of(&mut harness, "k1"), SendState::Waiting);

    // Entered and on no record as `claude` ended, it is back in the queue.
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.fact(Fact::BridgeExited);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Waiting);
}

#[test]
fn one_taken_back_went_nowhere_and_does_not_go_when_its_send_is_repeated() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    take_back(&mut harness, "k1");
    assert_eq!(state_of(&mut harness, "k1"), SendState::Withdrawn);
    assert_eq!(
        harness.send("k1", "one").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    assert_eq!(queue_texts(&harness), [queued("two")]);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Withdrawn);
    assert_eq!(state_of(&mut harness, "k2"), SendState::Waiting);
}

#[test]
fn is_known_for_an_hour() {
    let mut harness = Harness::started();
    harness.send("k1", "/config").ok();
    harness.advance(59 * 60_000);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
    harness.advance(2 * 60_000);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Unknown);

    // One that still waits is there to be seen, and taken back after that long it is told as such.
    let mut harness = held_for_the_person();
    harness.advance(61 * 60_000);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Waiting);
    take_back(&mut harness, "k1");
    assert_eq!(state_of(&mut harness, "k1"), SendState::Withdrawn);
}

#[test]
fn after_clear_it_is_looked_for_in_the_conversation_that_goes_on_too() {
    let mut harness = held_for_the_person();
    harness.line(cleared());
    assert!(harness.conversation.is_clearing());
    assert_eq!(state_of(&mut harness, "k1"), SendState::Waiting);
    take_back(&mut harness, "k1");
    assert_eq!(state_of(&mut harness, "k1"), SendState::Withdrawn);

    // The command itself, whose answer got lost.
    let mut harness = Harness::started();
    harness.send("k1", "/clear").ok();
    filled(&mut harness, None);
    harness.line(cleared());
    assert!(harness.conversation.is_clearing());
    assert_eq!(entered(&harness), ["/clear"]);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
}
