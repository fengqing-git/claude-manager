//! What became of a message by the key it went under, which a viewer asks whose connection
//! dropped before the answer.

mod support;

use cm_chat::conversation::{Fact, SendState, WithdrawnKey};
use cm_chat_proto::ChatCommandResult;
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::{entered, filled, queue_texts, queued};
use support::{Harness, NEXT_SESSION, at, event, turn_end, turn_start, user};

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

/// The daemon keeps its key, and hands it to the engine that goes on.
#[test]
fn one_taken_back_before_a_restart_went_nowhere_for_the_rest_of_its_hour() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    let sent = harness.now;
    harness.advance(10 * 60_000);
    take_back(&mut harness, "k1");
    let kept = harness.conversation.withdrawn(at(harness.now));
    let taken_back = WithdrawnKey {
        key: "k1".to_owned(),
        at: at(sent),
    };
    assert_eq!(kept, [taken_back]);

    let mut resumed = Harness::new();
    resumed.now = harness.now;
    let odd = WithdrawnKey {
        key: "bad key!".to_owned(),
        at: at(sent),
    };
    let given = kept.iter().cloned().chain([odd]).collect();
    let now = at(resumed.now);
    resumed.conversation.take_up_withdrawn(now, given);
    assert_eq!(state_of(&mut resumed, "k1"), SendState::Withdrawn);
    assert_eq!(state_of(&mut resumed, "k2"), SendState::Unknown);
    assert_eq!(
        resumed.send("k1", "one").ok(),
        Some(ChatCommandResult::Done)
    );
    assert!(queue_texts(&resumed).is_empty(), "it still goes nowhere");
    assert_eq!(state_of(&mut resumed, "k1"), SendState::Withdrawn);
    assert_eq!(resumed.conversation.withdrawn(now), kept, "for the next");

    let an_hour_on = at(sent + 60 * 60_000);
    assert!(harness.conversation.withdrawn(an_hour_on).is_empty());
    let mut late = Harness::new();
    late.conversation.take_up_withdrawn(an_hour_on, kept);
    let told = late.conversation.send_state(an_hour_on, "k1");
    assert_eq!(told, SendState::Unknown);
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

#[test]
fn one_taken_back_on_either_side_of_clear_went_nowhere_whichever_conversation_goes_on() {
    for is_named in [false, true] {
        let mut harness = Harness::started();
        harness.line(turn_start("t1"));
        harness.send("k1", "one").ok();
        harness.send("k2", "two").ok();
        take_back(&mut harness, "k1");
        harness.line(cleared());
        take_back(&mut harness, "k2");
        if is_named {
            let start = json!({ "kind": "turn_start", "turn": "t2", "session": NEXT_SESSION });
            harness.line(event(start));
        } else {
            harness.fact(Fact::BridgeExited);
        }
        assert!(!harness.conversation.is_clearing());
        for key in ["k1", "k2"] {
            let state = state_of(&mut harness, key);
            assert_eq!(state, SendState::Withdrawn, "{key}, named: {is_named}");
        }
        let kept = harness.conversation.withdrawn(at(harness.now));
        let keys: Vec<&str> = kept.iter().map(|kept| kept.key.as_str()).collect();
        assert_eq!(keys, ["k1", "k2"], "named: {is_named}");
    }
}
