//! A stop pressed before the turn has begun: what is still going in comes back, not sent, and a
//! turn that what was entered starts is stopped as it begins. The CLI lets a stop pass until then.

mod support;

use cm_chat::conversation::{Config, Observation, PersonMessages};
use cm_chat_proto::{ChatCommandResult, ConversationState, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::typing::{entered, enters, filled, last_fill, queue_texts, queued, state};
use support::{
    Harness, assert_matches, config, event, hello, image, ready, turn_end, turn_start, user,
};

fn stop(harness: &mut Harness, key: &str) {
    assert_eq!(
        harness.command(key, json!({ "kind": "stop" })).ok(),
        Some(ChatCommandResult::Done)
    );
}

fn aborts(harness: &Harness) -> usize {
    harness.sent("abort").len()
}

/// The box took the words; their Enter comes a moment later.
fn taken(harness: &mut Harness) {
    let request_id = last_fill(harness);
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id, "isFilled": true, "refusal": null }),
    ));
}

/// The words each `fill_prompt` that empties the box finds there.
fn cleared(harness: &Harness) -> Vec<String> {
    harness
        .sent("fill_prompt")
        .iter()
        .filter_map(|fill| fill["over"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_stop_after_the_enter_stops_its_turn_as_it_starts_and_no_other() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    stop(&mut harness, "s1");
    stop(&mut harness, "s2");
    harness.line(user("one"));
    assert_eq!(aborts(&harness), 0);
    harness.line(turn_start("t1"));
    assert_eq!(aborts(&harness), 1);
    harness.lines(vec![turn_end("t1", "aborted"), turn_start("t2")]);
    assert_eq!(aborts(&harness), 1);
}

#[test]
fn a_stop_is_forgotten_when_no_turn_comes_of_what_was_entered() {
    let mut late = Harness::started();
    late.send("k1", "one").ok();
    filled(&mut late, None);
    stop(&mut late, "s1");
    late.advance(20_500);
    late.line(turn_start("t1"));
    assert_eq!(aborts(&late), 0);
    let mut held = Harness::started();
    held.send("k1", "one").ok();
    filled(&mut held, None);
    stop(&mut held, "s1");
    held.line(event(
        json!({ "kind": "notice", "code": "submit_failed", "detail": "held" }),
    ));
    held.line(turn_start("t1"));
    assert_eq!(aborts(&held), 0);
}

#[test]
fn a_stop_before_the_enter_keeps_the_message_and_empties_the_box() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    taken(&mut harness);
    stop(&mut harness, "s1");
    harness.advance(200);
    assert!(harness.typed().is_empty());
    assert_eq!(cleared(&harness), ["one"]);
    assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
    assert_eq!(state(&harness), ConversationState::Idle);
    harness.advance(60_000);
    assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
    harness.line(turn_start("t1"));
    assert_eq!(aborts(&harness), 0);
}

#[test]
fn a_stop_before_the_box_has_the_words_empties_it_once_it_does() {
    for (refusal, expected) in [(None, vec!["one"]), (Some("draft"), Vec::new())] {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        stop(&mut harness, "s1");
        assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
        assert!(cleared(&harness).is_empty());
        filled(&mut harness, refusal);
        assert_eq!(cleared(&harness), expected);
        assert!(harness.typed().is_empty());
    }
}

#[test]
fn a_stop_brings_a_message_back_with_its_picture() {
    let mut harness = Harness::started();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": "see this", "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    taken(&mut harness);
    stop(&mut harness, "s1");
    assert_eq!(cleared(&harness), ["see this", " "]);
    assert_eq!(harness.viewer().queue[0].images, [image("p")]);
    // Another picture's row is not given this one.
    harness.line(event(
        json!({ "kind": "user", "text": "[Image #1] mine", "origin": "composer", "images": 1 }),
    ));
    assert_matches(
        harness.items().last().expect("a row"),
        json!({ "body": { "kind": "user", "text": "[Image #1] mine", "images": [] } }),
    );
}

#[test]
fn what_a_stop_brought_back_goes_only_when_the_person_sends_it_again() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.next_step("d1", "report").ok();
    filled(&mut harness, Some("draft"));
    harness.line(turn_end("t1", "answer"));
    harness.send("k1", "/compact").ok();
    stop(&mut harness, "s1");
    // The report's next try comes due meanwhile.
    harness.advance(60_000);
    assert_eq!(entered(&harness), ["report", "/compact"]);
    assert_eq!(
        harness.command("r1", json!({ "kind": "retry" })).ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(entered(&harness), ["report", "/compact", "/compact"]);
}

/// Sent while the first was still going in, then stopped.
fn stopped_with_one_behind(behind: &str) -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    harness.send("k2", behind).ok();
    stop(&mut harness, "s1");
    filled(&mut harness, None);
    assert_eq!(
        queue_texts(&harness),
        [("one".to_owned(), true), queued(behind)]
    );
    harness
}

fn take_back(harness: &mut Harness, entry: &str) {
    let action = json!({ "kind": "unqueue", "entry": entry, "isBackToBox": true });
    let taken = harness.command(&format!("u-{entry}"), action);
    assert!(
        matches!(taken, Ok(ChatCommandResult::Withdrawn { .. })),
        "{taken:?}"
    );
}

#[test]
fn what_waited_behind_a_stopped_message_goes_no_further_by_itself() {
    for behind in ["two", "/clear"] {
        let mut harness = stopped_with_one_behind(behind);
        take_back(&mut harness, "k1");
        assert_eq!(queue_texts(&harness), [(behind.to_owned(), true)]);
        // Anything heard would send a command that only waits its turn.
        harness.screen(Observation::ImageMarkers(0));
        harness.advance(60_000);
        assert_eq!(entered(&harness), ["one", ""], "{behind}");
        assert_eq!(
            harness.command("r1", json!({ "kind": "retry" })).ok(),
            Some(ChatCommandResult::Done)
        );
        assert_eq!(entered(&harness), ["one", "", behind]);
    }
}

#[test]
fn what_waited_behind_an_entered_message_waits_for_the_person_once_that_is_stopped() {
    for has_turn in [true, false] {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.send("k2", "two").ok();
        harness.send("k3", "/clear").ok();
        stop(&mut harness, "s1");
        if has_turn {
            harness.lines(vec![
                user("one"),
                turn_start("t1"),
                turn_end("t1", "aborted"),
            ]);
            assert_eq!(aborts(&harness), 1);
        }
        harness.advance(60_000);
        assert_eq!(state(&harness), ConversationState::Idle);
        assert_eq!(entered(&harness), ["one"], "{has_turn}");
        assert_eq!(
            queue_texts(&harness),
            [("two".to_owned(), true), queued("/clear")]
        );
        take_back(&mut harness, "k2");
        assert_eq!(queue_texts(&harness), [("/clear".to_owned(), true)]);
    }
}

#[test]
fn a_stop_while_the_queue_goes_in_leaves_the_conversation_free() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    harness.line(turn_end("t1", "answer"));
    stop(&mut harness, "s1");
    assert_eq!(
        queue_texts(&harness),
        [("one".to_owned(), true), queued("two")]
    );
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn a_stop_while_a_command_goes_in_is_for_the_message_entered_before_it_too() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.send("k2", "/compact").ok();
    stop(&mut harness, "s1");
    assert_eq!(queue_texts(&harness), [("/compact".to_owned(), true)]);
    harness.line(turn_start("t1"));
    assert_eq!(aborts(&harness), 1);
}

#[test]
fn a_stop_before_the_turn_changes_nothing_in_a_crews_conversation() {
    for person in [PersonMessages::NextStep, PersonMessages::AtOnce] {
        let mut harness = Harness::with(Config { person, ..config() });
        harness.lines(vec![ready(), hello()]);
        harness.send("k1", "one").ok();
        stop(&mut harness, "s1");
        filled(&mut harness, None);
        assert_eq!(enters(&harness), 1, "{person:?}");
        stop(&mut harness, "s2");
        harness.line(turn_start("t1"));
        assert_eq!(aborts(&harness), 0, "{person:?}");
    }
}
