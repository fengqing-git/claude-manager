//! A turn Claude Code cuts short by itself, for a prompt that came in before its answer began: the
//! next turn answers both. Nobody stopped it, so nothing says so and nothing waits for the person.

mod support;

use cm_chat::conversation::{Config, Fact, PersonMessages};
use cm_chat_proto::{ConversationState, ItemBody, TurnEndReason, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, enters, filled, last_fill, queue_texts, state};
use support::{Harness, config, event, hello, ready, text, turn_end, turn_start, user};

const NEWS: &str = "[News] a task is done";
const OPEN: &str = "[Claude Manager] What is open in this goal now: the redirect";

fn started(person: PersonMessages) -> Harness {
    let mut harness = Harness::with(Config { person, ..config() });
    harness.lines(vec![ready(), hello()]);
    harness.requests.clear();
    harness
}

fn cut(turn: &str) -> Value {
    event(
        json!({ "kind": "turn_end", "turn": turn, "reason": "aborted", "detail": "", "isCut": true }),
    )
}

fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read", "text": words }))
}

fn reference(words: &str) -> Value {
    let reference = "55555555-2222-4333-8444-555555555555";
    event(json!({ "kind": "user_ref", "ref": reference, "text": words }))
}

/// What was entered as `words` begins turn `turn`.
fn begins(harness: &mut Harness, words: &str, turn: &str) {
    filled(harness, None);
    harness.lines(vec![user(words), read(words), turn_start(turn)]);
}

/// `words` go in, the person's or the daemon's.
fn goes_in(harness: &mut Harness, key: &str, words: &str, is_persons: bool) {
    if is_persons {
        harness.send(key, words).ok();
    } else {
        harness.next_step(key, words).ok();
    }
    filled(harness, None);
}

/// The daemon's `words` go in behind the prompt whose turn runs.
fn behind(harness: &mut Harness, key: &str, words: &str) {
    harness.next_step(key, words).ok();
    filled(harness, None);
    harness.line(user(words));
}

/// How each turn is said to have ended.
fn ends(harness: &Harness) -> Vec<TurnEndReason> {
    let items = harness.items();
    let reason = |body: &ItemBody| match body {
        ItemBody::TurnEnd { reason, .. } => Some(*reason),
        _ => None,
    };
    items.iter().filter_map(|item| reason(&item.body)).collect()
}

fn notices(harness: &Harness) -> Vec<String> {
    let items = harness.items();
    let code = |body: &ItemBody| match body {
        ItemBody::Notice { code, .. } => Some(code.clone()),
        _ => None,
    };
    items.iter().filter_map(|item| code(&item.body)).collect()
}

/// Whoever wrote the two. Mostly the second is said to be read before the turn is said to be over.
#[test]
fn the_next_turn_answers_both_and_nobody_stopped_anything() {
    for (is_first_persons, is_second_persons, is_read_first) in [
        (false, false, true),
        (false, false, false),
        (false, true, true),
        (false, true, false),
        (true, false, true),
        (true, false, false),
        (true, true, true),
        (true, true, false),
    ] {
        let mut harness = started(PersonMessages::AtOnce);
        goes_in(&mut harness, "m1", "one", is_first_persons);
        harness.lines(vec![user("one"), read("one"), turn_start("t1")]);
        goes_in(&mut harness, "m2", "two", is_second_persons);
        harness.line(user("two"));
        let mut told = vec![reference("two"), read("two")];
        told.insert(if is_read_first { 2 } else { 0 }, cut("t1"));
        harness.lines(told);
        assert_eq!(state(&harness), ConversationState::Replying);
        harness.lines(vec![turn_start("t2"), text("t2", "0.0", "On both.")]);
        harness.advance(60_000);
        harness.line(turn_end("t2", "answer"));
        harness.advance(60_000);
        assert_eq!(entered(&harness), ["one", "two"], "each went in once");
        assert_eq!(enters(&harness), 2);
        assert_eq!(harness.sent("abort"), Vec::<Value>::new());
        assert_eq!(harness.kinds(), ["user", "user", "assistant", "turnEnd"]);
        assert_eq!(ends(&harness), [TurnEndReason::Done]);
        assert_eq!(state(&harness), ConversationState::Idle);
        assert_eq!(queue_texts(&harness), []);
        // What comes next goes in at once.
        harness.next_step("n3", NEWS).ok();
        assert_eq!(entered(&harness), ["one", "two", NEWS]);
    }
}

#[test]
fn nothing_goes_in_between_a_turn_cut_short_and_the_next() {
    for person in [
        PersonMessages::AfterTurn,
        PersonMessages::NextStep,
        PersonMessages::AtOnce,
    ] {
        let mut harness = started(person);
        harness.send("k1", "one").ok();
        begins(&mut harness, "one", "t1");
        // Typed in the terminal behind it.
        harness.lines(vec![user("two"), cut("t1")]);
        harness.send("k2", "three").ok();
        harness.advance(3_000);
        assert_eq!(state(&harness), ConversationState::Replying);
        assert_eq!(entered(&harness), ["one"]);
        assert_eq!(queue_texts(&harness), [("three".to_owned(), false)]);
        harness.lines(vec![
            turn_start("t2"),
            text("t2", "0.0", "Both."),
            turn_end("t2", "answer"),
        ]);
        assert_eq!(entered(&harness), ["one", "three"]);
        assert_eq!(notices(&harness), Vec::<String>::new());
        assert_eq!(ends(&harness), [TurnEndReason::Done]);
    }
}

#[test]
fn with_no_turn_after_it_it_broke_off_and_holds_nothing() {
    for is_another_read in [false, true] {
        let mut harness = started(PersonMessages::AtOnce);
        harness.next_step("n1", NEWS).ok();
        begins(&mut harness, NEWS, "t1");
        let mut went_in = vec![NEWS];
        if is_another_read {
            behind(&mut harness, "n2", OPEN);
            harness.line(read(OPEN));
            went_in.push(OPEN);
        }
        harness.line(cut("t1"));
        harness.advance(19_000);
        assert_eq!(state(&harness), ConversationState::Replying);
        assert_eq!(ends(&harness), []);
        harness.advance(1_500);
        assert_eq!(state(&harness), ConversationState::Failed);
        assert_eq!(notices(&harness), [notice::TURN_ERROR]);
        assert_eq!(ends(&harness), [TurnEndReason::Error]);
        harness.advance(60_000);
        assert_eq!(ends(&harness), [TurnEndReason::Error], "told once");
        assert_eq!(entered(&harness), went_in);
        went_in.push("[News] another");
        harness.next_step("n3", "[News] another").ok();
        assert_eq!(entered(&harness), went_in);
    }
}

/// It is gone on with once the conversation runs again.
#[test]
fn it_did_not_finish_when_the_program_ends_before_the_next_turn() {
    for is_followed in [false, true] {
        let mut harness = started(PersonMessages::AtOnce);
        harness.next_step("n1", NEWS).ok();
        begins(&mut harness, NEWS, "t1");
        harness.line(cut("t1"));
        assert!(harness.conversation.is_turn_unfinished());
        if is_followed {
            harness.lines(vec![turn_start("t2"), turn_end("t2", "answer")]);
        }
        harness.fact(Fact::BridgeExited);
        assert_eq!(harness.conversation.is_turn_unfinished(), !is_followed);
    }
}

/// Claude Code kept nothing of what came in behind it, or gave it back to its box.
#[test]
fn what_no_turn_began_with_goes_in_again_once() {
    for is_in_box in [false, true] {
        let mut harness = started(PersonMessages::AtOnce);
        harness.next_step("n1", NEWS).ok();
        begins(&mut harness, NEWS, "t1");
        behind(&mut harness, "n2", OPEN);
        harness.line(cut("t1"));
        harness.advance(1_500);
        let looks = last_fill(&harness);
        let refusal = (!is_in_box).then_some("absent");
        harness.line(event(json!({
            "kind": "prompt_filled", "requestId": looks, "isFilled": is_in_box, "refusal": refusal,
        })));
        if is_in_box {
            harness.advance(100);
        } else {
            harness.advance(20_000);
            filled(&mut harness, None);
        }
        assert_eq!(enters(&harness), 3);
        harness.lines(vec![
            user(OPEN),
            read(OPEN),
            turn_start("t2"),
            text("t2", "0.0", "On it."),
            turn_end("t2", "answer"),
        ]);
        harness.advance(60_000);
        assert_eq!(enters(&harness), 3);
        assert_eq!(notices(&harness), Vec::<String>::new());
        assert_eq!(ends(&harness), [TurnEndReason::Done]);
    }
}

#[test]
fn a_message_that_waited_goes_in_when_no_turn_follows() {
    let mut harness = started(PersonMessages::NextStep);
    harness.next_step("n1", NEWS).ok();
    begins(&mut harness, NEWS, "t1");
    harness.line(cut("t1"));
    harness.next_step("n2", OPEN).ok();
    assert_eq!(entered(&harness), [NEWS]);
    harness.advance(20_500);
    assert_eq!(entered(&harness), [NEWS, OPEN]);
    begins(&mut harness, OPEN, "t2");
    harness.lines(vec![text("t2", "0.0", "Both."), turn_end("t2", "answer")]);
    assert_eq!(notices(&harness), Vec::<String>::new());
    assert_eq!(ends(&harness), [TurnEndReason::Done]);
}
