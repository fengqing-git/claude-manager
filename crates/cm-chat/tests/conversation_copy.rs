//! Claude Code goes on in a copy of the conversation, for another account that took it up: a log
//! of its own under the copy's id, with the past that its record holds.

mod support;

use cm_chat::conversation::{Fact, HistoryBoundary, Observation};
use cm_chat_proto::{ChatEventBody, ItemBody, PermissionModeId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{ELSE, THERE, enters, filled, fills, queue_texts};
use support::{Harness, NEXT_SESSION, SESSION, chat_ref, event, turn_end, user};

fn copied(session: &str) -> Fact {
    Fact::GoesOnInCopy(session.to_owned())
}

fn first_turn(session: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": "t1", "session": session }))
}

fn texts(harness: &Harness) -> Vec<String> {
    let texts = harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::User { text, .. } => Some(text),
            _ => None,
        });
    texts.collect()
}

#[test]
fn the_copy_goes_on_with_its_past_and_its_title() {
    let mut harness = Harness::started();
    harness.fact(Fact::Title("Plan the release".into()));
    harness.fact(copied(&NEXT_SESSION.to_uppercase()));

    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert_eq!(harness.conversation.title(), "Plan the release");
    assert!(!harness.conversation.is_ended());
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::Latest,
        "what was said before is in its record"
    );
    let [(original, events)] = &harness.cleared[..] else {
        panic!("one log ended: {}", harness.cleared.len());
    };
    assert_eq!(original.chat(), &chat_ref(SESSION));
    assert!(original.is_ended());
    let next = events.iter().filter_map(|event| match &event.body {
        ChatEventBody::Cleared { next } => Some(next.clone()),
        _ => None,
    });
    assert_eq!(
        next.collect::<Vec<_>>(),
        [chat_ref(NEXT_SESSION)],
        "whoever follows the first log is told where it goes on"
    );
    assert_ne!(
        original.log().epoch(),
        harness.conversation.log().epoch(),
        "each has a log of its own"
    );

    // Its first turn names it again, and it is the same conversation still.
    harness.lines(vec![
        user("go on"),
        first_turn(NEXT_SESSION),
        turn_end("t1", "answer"),
    ]);
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert_eq!(harness.cleared.len(), 1);
    assert_eq!(texts(&harness), ["go on"]);
}

/// Without word of a copy, another session is a new conversation: nothing was said in it before.
#[test]
fn another_session_named_by_a_turn_has_no_past() {
    let mut harness = Harness::started();
    harness.lines(vec![user("go on"), first_turn(NEXT_SESSION)]);
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
    assert_eq!(
        harness.conversation.history_boundary(),
        HistoryBoundary::None
    );
}

#[test]
fn what_waits_to_go_in_goes_into_the_copy() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    let waiting = queue_texts(&harness);
    assert_eq!(waiting.len(), 1);
    harness.fact(copied(NEXT_SESSION));
    assert_eq!(queue_texts(&harness), waiting);
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
}

/// Such as the report of a sub-session that ended a turn while Claude Code asked whose the
/// conversation is.
#[test]
fn what_the_question_turned_away_goes_into_the_copy_once_it_is_gone() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, Some("dialog"));
    assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
    harness.fact(copied(NEXT_SESSION));
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    assert_eq!(fills(&harness), ["one", "one"]);
    filled(&mut harness, THERE);
    assert!(queue_texts(&harness).is_empty());
    assert_eq!(enters(&harness), 1);
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
}

#[test]
fn it_goes_on_in_a_copy_once_and_only_while_it_lives() {
    let mut harness = Harness::started();
    harness.fact(copied(SESSION));
    assert_eq!(harness.conversation.chat(), &chat_ref(SESSION));
    assert!(harness.cleared.is_empty(), "it is no copy of itself");

    // `/clear` ran: what goes on is a new conversation, whatever its name.
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    harness.fact(copied(NEXT_SESSION));
    assert_eq!(harness.conversation.chat(), &chat_ref(SESSION));
    assert!(harness.cleared.is_empty());

    let mut harness = Harness::started();
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.fact(copied(NEXT_SESSION));
    assert_eq!(harness.conversation.chat(), &chat_ref(SESSION));
}
