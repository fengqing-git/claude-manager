//! The CLI compacts the conversation: for a `/compact`, which is no turn, or by itself during one.
//! What the plugin and the terminal's box do is as Claude Code 2.1.356 showed it.

mod support;

use cm_chat_proto::{ChatCommandResult, ConversationState, ItemBody, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, filled, queue_texts, queued, state};
use support::{Harness, event, turn_end, turn_start, user};

const ESCAPE: &str = "\u{1b}";

fn compact(is_on: bool) -> Value {
    event(json!({ "kind": "compact", "isOn": is_on }))
}

/// What the CLI says last of a `/compact`, however it went.
fn command_over() -> Value {
    event(json!({ "kind": "command_output", "name": "compact", "args": "", "text": "" }))
}

/// `/compact` entered, and under way.
fn compacting(words: &str) -> Harness {
    let mut harness = Harness::started();
    harness.send("c1", words).ok();
    filled(&mut harness, None);
    harness.line(compact(true));
    harness
}

fn stop(harness: &mut Harness, key: &str) {
    assert_eq!(
        harness.command(key, json!({ "kind": "stop" })).ok(),
        Some(ChatCommandResult::Done)
    );
}

fn escapes(harness: &Harness) -> usize {
    let typed = harness.typed();
    typed.iter().filter(|typed| *typed == ESCAPE).count()
}

fn since(harness: &Harness) -> Option<i64> {
    let desktop = harness.conversation.chat_desktop();
    desktop.compacting_since.map(|at| at.as_millisecond())
}

#[test]
fn is_work_that_what_is_sent_meanwhile_waits_for() {
    let mut harness = compacting("/compact");
    let started = since(&harness);
    assert!(started.is_some());
    assert_eq!(state(&harness), ConversationState::Replying);
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.turn_started_at, None);

    assert_eq!(
        harness.send("k1", "then the tests").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    harness.advance(60_000);
    assert_eq!(since(&harness), started);
    assert_eq!(queue_texts(&harness), vec![queued("then the tests")]);

    harness.lines(vec![compact(false), command_over()]);
    assert_eq!(since(&harness), None);
    assert_eq!(
        entered(&harness).last().map(String::as_str),
        Some("then the tests")
    );
    assert_eq!(queue_texts(&harness), vec![]);
}

#[test]
fn a_stop_presses_esc_once_and_the_next_message_finds_an_empty_box() {
    let words = "/compact keep the names";
    let mut harness = compacting(words);
    stop(&mut harness, "s1");
    stop(&mut harness, "s2");
    assert_eq!(escapes(&harness), 1);
    assert!(harness.sent("abort").is_empty());
    // Stopped, it is only said to be done with the command.
    harness.line(command_over());
    assert_eq!(state(&harness), ConversationState::Idle);
    stop(&mut harness, "s3");
    assert_eq!(escapes(&harness), 1);

    harness.send("k1", "then the tests").ok();
    filled(&mut harness, Some("draft"));
    let fill = harness.sent("fill_prompt").pop().expect("a fill");
    assert_eq!((&fill["over"], &fill["text"]), (&json!(words), &json!(" ")));
    filled(&mut harness, None);
    assert_eq!(
        entered(&harness).last().map(String::as_str),
        Some("then the tests")
    );
}

#[test]
fn what_waits_goes_once_it_was_stopped_and_send_now_stops_it() {
    let mut harness = compacting("/compact");
    harness
        .command(
            "k1",
            json!({ "kind": "send", "text": "at once", "images": [], "when": "now" }),
        )
        .ok();
    assert_eq!(escapes(&harness), 1);
    assert_eq!(queue_texts(&harness), vec![queued("at once")]);
    harness.line(command_over());
    assert_eq!(queue_texts(&harness), vec![]);
    filled(&mut harness, Some("absent"));
    assert_eq!(
        entered(&harness).last().map(String::as_str),
        Some("at once")
    );
}

#[test]
fn one_that_never_says_it_is_over_ends_with_the_stop() {
    let mut harness = compacting("/compact");
    harness.send("k1", "then the tests").ok();
    stop(&mut harness, "s1");
    harness.advance(3_000);
    assert_eq!(since(&harness), None);
    assert_eq!(queue_texts(&harness), vec![]);

    let mut lost = compacting("/compact");
    lost.send("k1", "then the tests").ok();
    lost.line(event(json!({ "kind": "gap", "lost": 3 })));
    assert_eq!(since(&lost), None);
    assert_eq!(queue_texts(&lost), vec![]);
}

#[test]
fn during_a_turn_it_is_the_turn_that_is_stopped() {
    let mut harness = Harness::started();
    harness.lines(vec![user("go"), turn_start("t1"), compact(true)]);
    assert!(since(&harness).is_some());
    stop(&mut harness, "s1");
    assert_eq!((escapes(&harness), harness.sent("abort").len()), (0, 1));
    harness.line(turn_end("t1", "aborted"));
    assert_eq!(since(&harness), None);
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn a_turn_that_begins_with_one_is_not_late() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.line(compact(true));
    harness.advance(50_000);
    let has_warned = |harness: &Harness| {
        harness.items().iter().any(|item| {
            matches!(&item.body, ItemBody::Notice { code, .. } if code == notice::TURN_NOT_STARTED)
        })
    };
    assert!(!has_warned(&harness));
    assert_eq!(state(&harness), ConversationState::Replying);
    harness.line(compact(false));
    harness.advance(20_000);
    assert!(has_warned(&harness));
}
