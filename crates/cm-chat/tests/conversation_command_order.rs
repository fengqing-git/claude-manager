//! Slash commands among the messages that wait: each goes in the order it was written, alone, and
//! what was written after one waits until the CLI has it, so that `/clear` cuts where it was put.

mod support;

use cm_chat::conversation::{Config, Observation, PersonMessages};
use cm_chat_proto::{ChatCommandResult, ConversationState, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, enters, filled, queue_texts, queued, state};
use support::{
    Harness, NEXT_SESSION, assert_matches, config, event, hello, ready, turn_end, turn_start, user,
};

fn command_output(name: &str) -> Value {
    event(json!({ "kind": "command_output", "name": name, "args": "", "text": "" }))
}

/// `texts`, sent while a turn ran that has just ended.
fn waited(texts: &[&str]) -> Harness {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    for (index, text) in texts.iter().enumerate() {
        harness.send(&format!("k{index}"), text).ok();
    }
    harness.line(turn_end("t1", "answer"));
    harness
}

/// `command` entered after the turn of the message ahead of it, with `two` still behind it.
fn entered_before_two(command: &str) -> Harness {
    let mut harness = waited(&["one", command, "two"]);
    filled(&mut harness, None);
    harness.lines(vec![turn_start("t2"), turn_end("t2", "answer")]);
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one", command]);
    assert_eq!(enters(&harness), 2);
    harness
}

#[test]
fn a_command_waits_for_the_messages_written_before_it_and_goes_alone() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    assert_eq!(
        harness.send("k2", "/compact").ok(),
        Some(ChatCommandResult::Queued { position: 2 })
    );
    harness.send("k3", "two").ok();
    assert_eq!(
        queue_texts(&harness),
        [queued("one"), queued("/compact"), queued("two")]
    );
    assert!(entered(&harness).is_empty());
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, None);
    harness.line(turn_start("t2"));
    assert_eq!(entered(&harness), ["one"]);
    harness.line(turn_end("t2", "answer"));
    assert_eq!(entered(&harness), ["one", "/compact"]);
    filled(&mut harness, None);
    // Not before the CLI has the command.
    assert_eq!(entered(&harness), ["one", "/compact"]);
    harness.line(command_output("compact"));
    assert_eq!(entered(&harness), ["one", "/compact", "two"]);
}

#[test]
fn what_waits_behind_a_command_nobody_tells_of_goes_after_two_seconds() {
    let mut harness = entered_before_two("/compact");
    harness.advance(1500);
    assert_eq!(entered(&harness), ["one", "/compact"]);
    assert_eq!(state(&harness), ConversationState::Idle);
    harness.advance(500);
    assert_eq!(entered(&harness), ["one", "/compact", "two"]);
}

#[test]
fn what_waits_behind_a_command_that_starts_a_turn_waits_for_its_end() {
    for wait in [0, 5000] {
        let mut harness = entered_before_two("/review");
        harness.line(turn_start("t3"));
        harness.advance(wait);
        assert_eq!(entered(&harness), ["one", "/review"], "{wait}");
        harness.line(turn_end("t3", "answer"));
        assert_eq!(entered(&harness), ["one", "/review", "two"], "{wait}");
    }
}

#[test]
fn words_behind_a_command_whose_enter_the_cli_has_not_seen_go_again_by_themselves() {
    let mut harness = entered_before_two("/compact");
    harness.line(command_output("compact"));
    // The box still holds the command.
    filled(&mut harness, Some("draft"));
    assert!(!harness.kinds().contains(&"notice"));
    harness.advance(300);
    assert_eq!(entered(&harness), ["one", "/compact", "two", "two"]);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 3);
    assert!(harness.viewer().queue.is_empty());
}

#[test]
fn what_waits_behind_a_clear_goes_into_the_conversation_after_it() {
    let mut harness = entered_before_two("/clear");
    harness.line(command_output("clear"));
    harness.advance(2000);
    assert_eq!(entered(&harness), ["one", "/clear", "two"]);
    filled(&mut harness, None);
    harness.lines(vec![
        event(json!({ "kind": "turn_start", "turn": "t3", "session": NEXT_SESSION })),
        user("two"),
    ]);
    assert_eq!(harness.cleared.len(), 1);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "kind": "user", "text": "two" } }),
    );
}

#[test]
fn a_waiting_command_can_be_taken_back() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "/clear").ok();
    harness.send("k3", "two").ok();
    assert_eq!(
        harness
            .command("u1", json!({ "kind": "unqueue", "entry": "k2" }))
            .ok(),
        Some(ChatCommandResult::Done)
    );
    harness.line(turn_end("t1", "answer"));
    assert_eq!(entered(&harness), ["one\n\ntwo"]);
}

#[test]
fn a_command_waits_for_the_message_going_in_and_for_the_first_hello() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    assert_eq!(
        harness.send("k2", "/compact").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    filled(&mut harness, None);
    harness.line(turn_start("t1"));
    assert_eq!(entered(&harness), ["one"]);
    harness.line(turn_end("t1", "answer"));
    assert_eq!(entered(&harness), ["one", "/compact"]);
    let mut starting = Harness::new();
    starting.send("k1", "/compact").ok();
    starting.line(ready());
    assert!(entered(&starting).is_empty());
    starting.line(hello());
    assert_eq!(entered(&starting), ["/compact"]);
}

#[test]
fn a_command_waits_while_a_menu_holds_the_keys_and_goes_once_it_closes() {
    let mut harness = waited(&["one", "/compact"]);
    filled(&mut harness, Some("dialog"));
    harness
        .command("u1", json!({ "kind": "unqueue", "entry": "k0" }))
        .ok();
    assert_eq!(queue_texts(&harness), [queued("/compact")]);
    assert_eq!(entered(&harness), ["one"]);
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert_eq!(entered(&harness), ["one", "/compact"]);
}

/// A goal's 駕駛員 is cut short for the person's words alone.
#[test]
fn a_waiting_command_is_nothing_a_turn_is_cut_short_for() {
    let mut harness = Harness::with(Config {
        person: PersonMessages::AtOnce,
        ..config()
    });
    harness.lines(vec![ready(), hello(), turn_start("t1")]);
    harness.send("k1", "one").ok();
    harness.send("k2", "/compact").ok();
    harness.command("s1", json!({ "kind": "stop" })).ok();
    assert_eq!(harness.sent("abort"), [json!({ "type": "abort" })]);
}
