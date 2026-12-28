//! After a stop, in a conversation that answers its person at once, the daemon's own messages
//! start no turn: they wait for the person's next word.

mod support;

use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ItemBody, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{filled, last_fill};
use support::{Harness, config, event, hello, permission, ready, text, turn_end, turn_start, user};

const NEWS: &str = "[News] a task is done";

fn working() -> Harness {
    let mut harness = Harness::with(cm_chat::conversation::Config {
        person: PersonMessages::AtOnce,
        ..config()
    });
    harness.lines(vec![ready(), hello()]);
    harness.requests.clear();
    harness.lines(vec![
        turn_start("t1"),
        event(json!({ "kind": "step", "model": "opus", "effort": "high" })),
    ]);
    harness
}

fn stop(harness: &mut Harness) {
    harness
        .command_from(
            ViewerKind::Desktop,
            "s1",
            json!({ "kind": "stop" }),
            Vec::new(),
        )
        .ok();
}

/// News in the CLI's own queue, and nothing of the person's.
fn with_news() -> Harness {
    let mut harness = working();
    harness.next_step("news-1", NEWS).ok();
    filled(&mut harness, None);
    harness.line(user(NEWS));
    harness
}

/// What was entered in the box, its clearing left out.
fn entered(harness: &Harness) -> Vec<String> {
    let mut entered = support::typing::entered(harness);
    entered.retain(|text| !text.is_empty());
    entered
}

fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read", "text": words }))
}

fn waiting(harness: &Harness) -> Vec<String> {
    let untaken = harness.conversation.untaken();
    untaken.into_iter().map(|message| message.key).collect()
}

fn users(harness: &Harness) -> Vec<String> {
    let items = harness.items().into_iter();
    items
        .filter_map(|item| match item.body {
            ItemBody::User { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

fn looked(harness: &mut Harness, refusal: Option<&str>) {
    let request_id = last_fill(harness);
    harness.line(event(
        json!({ "kind": "prompt_filled", "requestId": request_id,
        "isFilled": refusal.is_none(), "refusal": refusal }),
    ));
    harness.advance(100);
}

#[test]
fn the_plugin_knows_the_daemons_words_and_never_the_persons() {
    let mut harness = with_news();
    harness.send("k1", "Change of plan").ok();
    filled(&mut harness, None);
    let own = harness.sent("own_words");
    assert_eq!(own.len(), 1, "{own:?}");
    assert_eq!(own[0]["text"], NEWS);
}

#[test]
fn a_turn_the_plugin_ended_before_it_began_leaves_the_news_in_the_conversation() {
    let mut harness = with_news();
    stop(&mut harness);
    harness.lines(vec![
        turn_end("t1", "aborted"),
        read(NEWS),
        turn_start("t2"),
        turn_end("t2", "aborted"),
    ]);
    harness.advance(60_000);
    assert!(waiting(&harness).is_empty(), "it was read in");
    assert_eq!(users(&harness), [NEWS]);
    assert_eq!(entered(&harness), [NEWS], "nothing is typed again");
}

#[test]
fn what_the_cli_let_go_of_waits_for_the_persons_next_word() {
    let mut harness = with_news();
    stop(&mut harness);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(2_000);
    looked(&mut harness, Some("absent"));
    harness.advance(60_000);
    assert_eq!(waiting(&harness), ["news-1"]);
    assert_eq!(entered(&harness), [NEWS], "not entered again");
    harness.send("k1", "Where are we?").ok();
    assert_eq!(entered(&harness), [NEWS, "Where are we?"]);
    filled(&mut harness, None);
    harness.lines(vec![
        user("Where are we?"),
        turn_start("t2"),
        read("Where are we?"),
        text("t2", "0.0", "Half way."),
    ]);
    assert_eq!(
        entered(&harness),
        [NEWS, "Where are we?", NEWS],
        "behind the person"
    );
}

#[test]
fn what_the_cli_gave_back_leaves_the_box() {
    let mut harness = with_news();
    stop(&mut harness);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(2_000);
    let look = harness.sent("fill_prompt").pop().unwrap();
    assert_eq!((&look["text"], &look["over"]), (&json!(" "), &json!(NEWS)));
    looked(&mut harness, None);
    harness.advance(60_000);
    assert_eq!(waiting(&harness), ["news-1"]);
    assert_eq!(entered(&harness), [NEWS]);
}

/// Its words were on their way into the box as the turn was stopped.
#[test]
fn news_that_was_going_in_leaves_the_box_and_waits_too() {
    for is_filled in [false, true] {
        let mut harness = working();
        harness.next_step("news-1", NEWS).ok();
        let request_id = last_fill(&harness);
        let told = event(json!({ "kind": "prompt_filled", "requestId": request_id,
            "isFilled": true, "refusal": null }));
        if is_filled {
            harness.line(told.clone());
        }
        stop(&mut harness);
        harness.line(turn_end("t1", "aborted"));
        let look = harness.sent("fill_prompt").pop().expect("emptied");
        assert_eq!((&look["text"], &look["over"]), (&json!(" "), &json!(NEWS)));
        harness.advance(60_000);
        assert_eq!(waiting(&harness), ["news-1"]);
        assert!(harness.typed().is_empty(), "filled: {is_filled}");
        assert_eq!(entered(&harness), [NEWS]);
        harness.send("k1", "Where are we?").ok();
        while harness.typed().is_empty() {
            filled(&mut harness, None);
        }
        harness.lines(vec![
            user("Where are we?"),
            turn_start("t2"),
            read("Where are we?"),
            text("t2", "0.0", "Half way."),
        ]);
        if !is_filled {
            // What was asked for at first may come there yet.
            filled(&mut harness, Some("absent"));
        }
        assert_eq!(entered(&harness), [NEWS, "Where are we?", NEWS]);
    }
}

/// The turn was cut short for a message that it read just before: nothing of the person's goes on,
/// and the news would wait for a word that may never come. A slow `claude` stops late.
#[test]
fn news_goes_on_when_the_message_the_turn_was_cut_short_for_was_read_by_then() {
    for (is_going, late) in [(false, 0), (true, 0), (false, 5_000)] {
        let mut harness = working();
        harness.send("k1", "Change of plan").ok();
        filled(&mut harness, None);
        harness.line(user("Change of plan"));
        if is_going {
            harness.advance(5_900);
            harness.next_step("news-1", NEWS).ok();
        }
        harness.advance(if is_going { 100 } else { 6_000 });
        assert_eq!(harness.sent("abort").len(), 1, "for the message");
        if !is_going {
            harness.next_step("news-1", NEWS).ok();
        }
        harness.line(read("Change of plan"));
        harness.advance(late);
        harness.line(turn_end("t1", "aborted"));
        filled(&mut harness, None);
        assert_eq!(entered(&harness), ["Change of plan", NEWS], "{is_going}");
        assert_eq!(harness.typed(), ["\r", "\r"], "{is_going} {late}");
    }
}

/// The person stopped it as well, whether the turn was being cut short for their message or not.
#[test]
fn news_waits_when_the_person_stopped_the_turn_that_read_their_message() {
    for (ms, is_read_first) in [(0, false), (6_000, false), (6_000, true)] {
        let mut harness = working();
        harness.send("k1", "Change of plan").ok();
        filled(&mut harness, None);
        harness.line(user("Change of plan"));
        harness.advance(ms);
        assert_eq!(harness.sent("abort").len(), usize::from(ms > 0));
        harness.next_step("news-1", NEWS).ok();
        if is_read_first {
            harness.line(read("Change of plan"));
        }
        stop(&mut harness);
        if !is_read_first {
            harness.line(read("Change of plan"));
        }
        harness.line(turn_end("t1", "aborted"));
        harness.advance(60_000);
        assert_eq!(waiting(&harness), ["news-1"], "{ms} {is_read_first}");
    }
}

#[test]
fn news_not_entered_yet_waits_too_and_can_be_taken_back_by_its_key() {
    let mut harness = working();
    harness.line(permission("7"));
    harness.next_step("news-1", NEWS).ok();
    assert!(entered(&harness).is_empty(), "a card holds the terminal");
    harness.lines(vec![
        turn_end("t1", "aborted"),
        json!({ "type": "permission_cancel", "id": "7", "reason": "aborted" }),
    ]);
    harness.advance(60_000);
    assert!(entered(&harness).is_empty());
    assert_eq!(waiting(&harness), ["news-1"]);
    harness
        .command_from(
            ViewerKind::Desktop,
            "u1",
            json!({ "kind": "unqueue", "entry": "news-1" }),
            Vec::new(),
        )
        .ok();
    assert!(waiting(&harness).is_empty());
}

#[test]
fn a_turn_that_ended_by_itself_is_followed_by_the_news() {
    let mut harness = working();
    harness.line(permission("7"));
    harness.next_step("news-1", NEWS).ok();
    harness.lines(vec![
        json!({ "type": "permission_cancel", "id": "7", "reason": "aborted" }),
        turn_end("t1", "answer"),
    ]);
    harness.advance(2_000);
    assert_eq!(entered(&harness), [NEWS]);
}
