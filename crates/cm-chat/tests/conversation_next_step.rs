//! Messages of the daemon's own for the next step: entered into the CLI's box while the turn
//! still runs, where the CLI queues them and reads them at its next step.

mod support;

use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ChatCommandResult, ConversationState, ItemBody};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::{entered, enters, filled, idle, queue_texts, queued, state};
use support::{Harness, event, turn_end, turn_start, user};

#[test]
fn goes_in_while_the_turn_runs_ahead_of_what_waits_for_its_end() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "when you are done").ok();
    assert_eq!(
        harness.next_step("k2", "at your next step").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    assert_eq!(entered(&harness), ["at your next step"]);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert_eq!(queue_texts(&harness), [queued("when you are done")]);
    harness.line(user("at your next step"));
    assert_eq!(state(&harness), ConversationState::Replying);
    // The turn goes on; its end hands over what waited for it.
    harness.line(turn_end("t1", "answer"));
    assert_eq!(
        entered(&harness),
        ["at your next step", "when you are done"]
    );
}

#[test]
fn several_go_in_one_after_the_other_and_never_with_what_waits() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.next_step("k1", "one").ok();
    harness.next_step("k2", "two").ok();
    harness.next_step("k3", "three").ok();
    assert_eq!(entered(&harness), ["one"]);
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one", "two\n\nthree"]);
    filled(&mut harness, None);
    assert!(harness.viewer().queue.is_empty());
    assert_eq!(enters(&harness), 2);
}

#[test]
fn waits_while_a_card_or_the_terminal_holds_the_box_and_goes_after() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.line(event(
        json!({ "kind": "attention", "reason": "permission", "message": "m", "skipped": false }),
    ));
    harness.next_step("k1", "later").ok();
    assert!(entered(&harness).is_empty());
    harness.line(event(
        json!({ "kind": "text", "turn": "t1", "block": "b", "text": "on" }),
    ));
    assert_eq!(entered(&harness), ["later"]);
}

#[test]
fn a_draft_in_the_box_only_delays_it() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.next_step("k1", "hello").ok();
    filled(&mut harness, Some("draft"));
    assert_eq!(queue_texts(&harness), [("hello".to_owned(), true)]);
    harness.advance(5_000);
    assert_eq!(entered(&harness), ["hello", "hello"]);
    filled(&mut harness, Some("draft"));
    harness.advance(5_000);
    assert_eq!(entered(&harness).len(), 2, "ever more seldom");
    harness.advance(5_000);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert!(harness.viewer().queue.is_empty());
    let notices = harness
        .items()
        .into_iter()
        .filter(|item| matches!(item.body, ItemBody::Notice { .. }));
    assert_eq!(notices.count(), 1, "said once");
}

/// The person's words went ahead of it, and the box took them.
#[test]
fn what_a_draft_kept_out_goes_right_behind_what_went_in() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.next_step("d1", "news").ok();
    filled(&mut harness, Some("draft"));
    harness.send("k1", "mine").ok();
    filled(&mut harness, Some("draft"));
    harness.advance(5_000);
    assert_eq!(entered(&harness), ["news", "mine", "mine"]);
    filled(&mut harness, None);
    harness.lines(vec![
        user("mine"),
        turn_start("t1"),
        turn_end("t1", "answer"),
    ]);
    assert_eq!(entered(&harness).last().expect("a fill"), "news");
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
}

/// No turn runs, and nothing else is to happen before that goes.
#[test]
fn what_stands_behind_a_message_that_is_taken_back_goes_when_that_one_was_due() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    filled(&mut harness, Some("draft"));
    let entry = harness.viewer().queue[0].id.clone();
    harness
        .command("k3", json!({ "kind": "unqueue", "entry": entry }))
        .ok();
    assert_eq!(queue_texts(&harness), [queued("two")]);
    harness.advance(5_000);
    assert_eq!(entered(&harness), ["one", "two"]);
}

#[test]
fn a_draft_between_turns_delays_it_however_often_it_is_there() {
    let mut harness = Harness::started();
    harness.next_step("k1", "hello").ok();
    for (refusal, wait) in [(1, 5_000), (2, 10_000), (3, 20_000), (4, 40_000)] {
        assert_eq!(entered(&harness).len(), refusal);
        filled(&mut harness, Some("draft"));
        assert_eq!(state(&harness), ConversationState::Idle, "free to be told");
        harness.advance(wait);
    }
    assert_eq!(entered(&harness).len(), 5);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
}

#[test]
fn one_entered_as_the_turn_ended_starts_the_next_turn() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.next_step("k1", "hello").ok();
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert_eq!(state(&harness), ConversationState::Replying, "handed over");
    harness.line(user("hello"));
    harness.line(turn_start("t2"));
    harness.line(turn_end("t2", "answer"));
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn sends_at_once_while_nothing_runs() {
    let mut harness = Harness::started();
    assert_eq!(
        harness.next_step("k1", "hello").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(entered(&harness), ["hello"]);
}
