//! Messages typed into the terminal and the queue they wait in while Claude works: the desktop's
//! `queue/waitingQueue.test.ts` and `chatModel.test.ts` (hand-overs), with the plugin's answers
//! to `fill_prompt` and the bridge's to `image` played as they come.

mod support;

use cm_chat::conversation::{CommandRefused, Config, Fact, PersonMessages};
use cm_chat_proto::limits::MAX_QUEUE;
use cm_chat_proto::{
    CannotSend, ChatCommandResult, ConversationState, ItemBody, ViewerKind, notice,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{entered, enters, filled, fills, last_fill, queue_texts, queued, state};
use support::{Harness, assert_matches, config, event, hello, ready, turn_end, turn_start, user};

#[test]
fn sends_at_once_while_idle_as_one_hand_over_that_keeps_it_busy_until_its_turn() {
    let mut harness = Harness::started();
    assert_eq!(
        harness.send("k1", "  hello  ").ok(),
        Some(ChatCommandResult::Done)
    );
    assert_eq!(
        harness.sent("fill_prompt"),
        [
            json!({ "type": "fill_prompt", "requestId": "tp-1", "text": "hello ", "mode": "replace" })
        ]
    );
    assert_eq!(state(&harness), ConversationState::Replying);
    filled(&mut harness, None);
    assert_eq!(harness.typed(), ["\r"]);
    // The row is the CLI's word on what its box sent.
    assert!(harness.items().is_empty());
    harness.line(user("hello"));
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "kind": "user", "text": "hello", "fromQueue": false } }),
    );
    harness.line(turn_start("t1"));
    harness.advance(30_000);
    assert_eq!(state(&harness), ConversationState::Replying);
    harness.line(turn_end("t1", "answer"));
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn keeps_a_message_the_terminals_box_will_not_take_and_frees_the_conversation() {
    let mut harness = Harness::started();
    harness.send("k1", "hello").ok();
    filled(&mut harness, Some("draft"));
    assert!(harness.typed().is_empty());
    assert_matches(
        harness.items().last().expect("a notice"),
        json!({ "body": { "kind": "notice", "code": "submit_blocked", "params": { "detail": "draft" } } }),
    );
    assert_eq!(queue_texts(&harness), [("hello".to_owned(), true)]);
    assert_eq!(state(&harness), ConversationState::Idle);
}

#[test]
fn queues_while_a_turn_runs_and_hands_the_queue_over_when_the_turn_ends() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    assert_eq!(
        harness.send("k1", "first").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    assert_eq!(
        harness.send("k2", "second").ok(),
        Some(ChatCommandResult::Queued { position: 2 })
    );
    assert_eq!(queue_texts(&harness), [queued("first"), queued("second")]);
    assert!(entered(&harness).is_empty());
    harness.line(turn_end("t1", "answer"));
    assert_eq!(entered(&harness), ["first\n\nsecond"]);
    assert!(harness.viewer().queue.is_empty());
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 1);
    assert_eq!(state(&harness), ConversationState::Replying);
}

#[test]
fn gives_the_row_the_cli_reports_for_a_handed_over_batch_the_waiting_look_and_no_other() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "first").ok();
    harness.send("k2", "second").ok();
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, None);
    harness.lines(vec![
        user("first\n\nsecond"),
        turn_start("t2"),
        turn_end("t2", "answer"),
    ]);
    harness.send("k3", "typed now").ok();
    filled(&mut harness, None);
    harness.line(user("typed now"));
    let rows: Vec<(String, bool)> = harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::User {
                text, from_queue, ..
            } => Some((text, from_queue)),
            _ => None,
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("first\n\nsecond".to_owned(), true),
            ("typed now".to_owned(), false)
        ]
    );
}

#[test]
fn hands_the_queue_over_however_the_turn_ends() {
    let mut harness = Harness::started();
    for (count, reason) in ["end", "aborted", "error"].into_iter().enumerate() {
        harness.line(turn_start(reason));
        harness.send(&format!("k-{reason}"), reason).ok();
        harness.line(turn_end(reason, reason));
        filled(&mut harness, None);
        assert_eq!(enters(&harness), count + 1);
        assert_eq!(entered(&harness).last().map(String::as_str), Some(reason));
        harness.line(turn_start(&format!("{reason}-next")));
        harness.line(turn_end(&format!("{reason}-next"), "answer"));
    }
}

#[test]
fn queues_while_a_hand_over_waits_for_its_turn_too() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    assert_eq!(
        harness.send("k2", "two").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    filled(&mut harness, None);
    assert_eq!(entered(&harness), ["one"]);
}

#[test]
fn never_holds_a_slash_command() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    assert_eq!(
        harness.send("k1", "/compact").ok(),
        Some(ChatCommandResult::Done)
    );
    assert!(harness.viewer().queue.is_empty());
    assert_eq!(entered(&harness), ["/compact"]);
    filled(&mut harness, None);
    assert_eq!(harness.typed(), ["\r"]);
}

#[test]
fn takes_slash_commands_from_the_desktop_only() {
    let mut harness = Harness::started();
    let sent = harness.command_from(
        ViewerKind::Phone,
        "p1",
        json!({ "kind": "send", "text": "  /compact" }),
        Vec::new(),
    );
    assert!(matches!(sent, Err(CommandRefused::Invalid(_))), "{sent:?}");
    assert!(harness.requests.is_empty());
}

#[test]
fn refuses_a_message_when_the_queue_is_full() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    for index in 0..MAX_QUEUE {
        assert!(
            harness
                .send(&format!("k{index}"), &format!("m{index}"))
                .is_ok()
        );
    }
    let status = harness.viewer().status.expect("a status");
    assert_eq!(status.cannot_send, Some(CannotSend::QueueFull));
    let refused = harness.send("one-more", "one too many");
    assert!(
        matches!(refused, Err(CommandRefused::Busy(CannotSend::QueueFull))),
        "{refused:?}"
    );
    assert_eq!(harness.viewer().queue.len(), MAX_QUEUE);
}

#[test]
fn send_now_queues_first_then_stops_the_turn_and_its_end_hands_everything_over() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "waiting").ok();
    let now = harness.command(
        "k2",
        json!({ "kind": "send", "text": "and this", "when": "now" }),
    );
    assert_eq!(now.ok(), Some(ChatCommandResult::Queued { position: 2 }));
    assert_eq!(harness.sent("abort").len(), 1);
    harness.line(turn_end("t1", "aborted"));
    assert_eq!(entered(&harness), ["waiting\n\nand this"]);
}

#[test]
fn counts_a_hand_over_that_starts_no_turn_in_20_s_as_ended_and_sends_what_waits() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.send("k2", "two").ok();
    assert_eq!(state(&harness), ConversationState::Replying);
    harness.advance(19_000);
    assert_eq!(fills(&harness), ["one"]);
    harness.advance(1500);
    assert_eq!(fills(&harness), ["one", "two"]);
    filled(&mut harness, None);
    assert_eq!(enters(&harness), 2);
    harness.line(user("two"));
    assert_matches(
        harness.items().last().expect("a row"),
        json!({ "body": { "text": "two", "fromQueue": true } }),
    );
}

/// What the notices say of messages that started no turn.
fn not_started(harness: &Harness) -> Vec<String> {
    harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::Notice { code, mut params } if code == notice::TURN_NOT_STARTED => {
                Some(params.remove(notice::DETAIL).unwrap_or_default())
            }
            _ => None,
        })
        .collect()
}

/// Nothing else holds the words by then but, where the Enter was lost, the terminal's box.
#[test]
fn says_which_message_started_no_turn_in_20_s() {
    for is_stopped in [false, true] {
        let mut harness = Harness::started();
        harness.send("k1", "fix the login page").ok();
        filled(&mut harness, None);
        if is_stopped {
            harness.command("s1", json!({ "kind": "stop" })).ok();
        }
        harness.advance(19_000);
        assert!(not_started(&harness).is_empty());
        harness.advance(1500);
        assert_eq!(not_started(&harness), ["fix the login page"]);
        assert_eq!(state(&harness), ConversationState::Idle);
        // The next one is on its own.
        harness.send("k2", "again").ok();
        filled(&mut harness, None);
        harness.lines(vec![
            user("again"),
            turn_start("t1"),
            turn_end("t1", "answer"),
        ]);
        harness.advance(60_000);
        assert_eq!(not_started(&harness).len(), 1);
    }
}

/// The end of a background task starts a turn of its own, and the CLI reads what was entered
/// meanwhile once that is over.
#[test]
fn a_message_entered_ahead_of_or_during_another_turn_has_its_20_s_from_that_ones_end() {
    for is_before_the_enter in [false, true] {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        if is_before_the_enter {
            let request_id = last_fill(&harness);
            harness.lines(vec![
                event(json!({ "kind": "prompt_filled", "requestId": request_id,
                    "isFilled": true, "refusal": null })),
                turn_start("task"),
            ]);
            harness.advance(100);
        } else {
            filled(&mut harness, None);
            harness.line(turn_start("task"));
        }
        assert_eq!(enters(&harness), 1);
        harness.advance(90_000);
        assert!(not_started(&harness).is_empty(), "it waits its turn");
        harness.line(turn_end("task", "answer"));
        harness.advance(19_900);
        assert!(not_started(&harness).is_empty());
        harness.advance(200);
        assert_eq!(not_started(&harness), ["one"]);
        harness.advance(60_000);
        assert_eq!(not_started(&harness).len(), 1);
    }
}

#[test]
fn nothing_is_said_of_one_whose_turn_starts_after_another() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.line(turn_start("task"));
    harness.advance(60_000);
    harness.line(turn_end("task", "answer"));
    harness.advance(5_000);
    harness.lines(vec![
        user("one"),
        turn_start("t1"),
        turn_end("t1", "answer"),
    ]);
    harness.advance(60_000);
    assert!(not_started(&harness).is_empty());
}

#[test]
fn says_nothing_of_a_message_the_cli_told_of() {
    let failed = event(json!({ "kind": "notice", "code": "submit_failed", "detail": "held" }));
    let told = [
        vec![user("one")],
        vec![user("one"), turn_start("t1")],
        vec![failed],
    ];
    for lines in told {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.lines(lines.clone());
        harness.advance(60_000);
        assert!(not_started(&harness).is_empty(), "{lines:?}");
    }
    // What the daemon sent into a crew's conversation it follows by itself.
    let mut crew = Harness::with(Config {
        person: PersonMessages::NextStep,
        ..config()
    });
    crew.lines(vec![ready(), hello()]);
    crew.next_step("d1", "one").ok();
    filled(&mut crew, None);
    crew.advance(60_000);
    assert!(not_started(&crew).is_empty());
}

#[test]
fn forgets_that_a_batch_came_from_the_queue_once_its_hand_over_times_out() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "queued").ok();
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, None);
    harness.advance(20_500);
    assert_eq!(state(&harness), ConversationState::Idle);
    harness.line(user("typed in the terminal"));
    assert_matches(
        harness.items().last().expect("a row"),
        json!({ "body": { "fromQueue": false } }),
    );
}

#[test]
fn frees_the_conversation_when_a_hand_over_reaches_no_turn() {
    let ends: Vec<Value> = vec![
        event(json!({ "kind": "notice", "code": "submit_failed", "detail": "held" })),
        event(json!({ "kind": "gap", "lost": 2 })),
        turn_end("t", "answer"),
    ];
    for end in ends {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.line(end.clone());
        assert_eq!(state(&harness), ConversationState::Idle, "{end}");
    }
}

#[test]
fn takes_a_message_out_of_the_queue() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "drop me").ok();
    harness.send("k2", "keep me").ok();
    let entry = harness.viewer().queue[0].id.clone();
    assert!(
        harness
            .command("k3", json!({ "kind": "unqueue", "entry": entry }))
            .is_ok()
    );
    assert_eq!(queue_texts(&harness), [queued("keep me")]);
    let missing = harness.command("k4", json!({ "kind": "unqueue", "entry": "nothing" }));
    assert!(
        matches!(missing, Err(CommandRefused::NoEntry)),
        "{missing:?}"
    );
}

/// `one` turned away by a draft, with `two` behind it.
fn refused_with_one_behind() -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    filled(&mut harness, Some("draft"));
    assert_eq!(
        queue_texts(&harness),
        [("one".to_owned(), true), queued("two")]
    );
    harness
}

#[test]
fn what_a_failed_message_kept_back_waits_for_the_person_once_that_is_taken_out() {
    let mut harness = refused_with_one_behind();
    harness
        .command("u1", json!({ "kind": "unqueue", "entry": "k1" }))
        .ok();
    assert_eq!(queue_texts(&harness), [("two".to_owned(), true)]);
    harness.command("r1", json!({ "kind": "retry" })).ok();
    assert_eq!(entered(&harness), ["one", "two"]);
    // While a turn runs its end sends it.
    let mut working = refused_with_one_behind();
    working.line(turn_start("t1"));
    working
        .command("u1", json!({ "kind": "unqueue", "entry": "k1" }))
        .ok();
    assert_eq!(queue_texts(&working), [queued("two")]);
    working.line(turn_end("t1", "answer"));
    assert_eq!(entered(&working), ["one", "two"]);
}

#[test]
fn send_now_takes_a_message_the_box_turned_away_along() {
    let mut harness = refused_with_one_behind();
    harness.line(turn_start("t1"));
    let now = json!({ "kind": "send", "text": "three", "images": [], "when": "now" });
    assert_eq!(
        harness.command("k3", now).ok(),
        Some(ChatCommandResult::Queued { position: 3 })
    );
    assert_eq!(harness.sent("abort").len(), 1);
    harness.line(turn_end("t1", "aborted"));
    assert_eq!(entered(&harness), ["one", "one\n\ntwo\n\nthree"]);
}

#[test]
fn keeps_what_waits_when_the_conversation_ends() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.fact(Fact::BridgeExited);
    assert_eq!(queue_texts(&harness), [queued("one")]);
    let refused = harness.send("k2", "two");
    assert!(matches!(refused, Err(CommandRefused::Ended)), "{refused:?}");
}

#[test]
fn holds_a_first_message_until_the_plugin_says_hello() {
    let mut harness = Harness::new();
    assert_eq!(
        harness.send("k1", "start here").ok(),
        Some(ChatCommandResult::Queued { position: 1 })
    );
    harness.line(support::ready());
    assert!(entered(&harness).is_empty());
    harness.line(support::hello());
    assert_eq!(entered(&harness), ["start here"]);
}
