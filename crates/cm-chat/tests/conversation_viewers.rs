//! Several viewers of one conversation: whose answer a card took, what a later one is told, a
//! message taken back into the box, and a card the bridge says it answered, which a replay of its
//! log holds too (`protocol.md`, 指令 and 對照表).

mod support;

use cm_chat::conversation::{CommandRefused, Config, Fact, PersonMessages, WaitingMessage};
use cm_chat_proto::limits::{MAX_QUEUE, MAX_VIEWER_NAME_CHARS};
use cm_chat_proto::{CannotSend, CardState, ChatCommandResult, ItemBody, ViewerKind, ViewerRef};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, assert_matches, image, permission, turn_start};

fn answer(card: &str) -> Value {
    json!({ "kind": "answer", "card": card,
        "answer": { "kind": "permission", "decision": "allow" } })
}

fn window(id: &str) -> ViewerRef {
    ViewerRef {
        id: id.to_owned(),
        name: None,
    }
}

fn card_state(harness: &Harness, id: &str) -> CardState {
    let item = harness
        .items()
        .into_iter()
        .find(|item| item.id == id)
        .expect("the card");
    match item.body {
        ItemBody::Card(card) => card.state,
        other => panic!("not a card: {other:?}"),
    }
}

#[test]
fn says_on_the_card_which_viewer_answered_it_first() {
    let mut harness = Harness::started();
    harness.line(permission("4"));
    let first = harness.command_by(
        window("tab-2"),
        ViewerKind::Desktop,
        "k1",
        answer("request-4"),
        Vec::new(),
    );
    assert_eq!(first.ok(), Some(ChatCommandResult::Done));
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "state": { "state": "answered", "by": "desktop", "viewer": { "id": "tab-2" } } } }),
    );
    let phone = ViewerRef {
        id: "phone-9".to_owned(),
        name: Some("Zoe's phone".to_owned()),
    };
    let later = harness.command_by(
        phone,
        ViewerKind::Phone,
        "k2",
        answer("request-4"),
        Vec::new(),
    );
    let Ok(ChatCommandResult::AlreadyAnswered { item }) = later else {
        panic!("not already answered: {later:?}");
    };
    assert_matches(
        &item,
        json!({ "body": { "state": { "state": "answered", "viewer": { "id": "tab-2" } } } }),
    );
}

#[test]
fn keeps_a_phones_name_within_its_limit() {
    let mut harness = Harness::started();
    harness.line(permission("1"));
    let phone = ViewerRef {
        id: "p".to_owned(),
        name: Some("名".repeat(100)),
    };
    harness
        .command_by(
            phone,
            ViewerKind::Phone,
            "k1",
            answer("request-1"),
            Vec::new(),
        )
        .ok();
    let CardState::Answered { viewer, .. } = card_state(&harness, "request-1") else {
        panic!("not answered");
    };
    let name = viewer.and_then(|viewer| viewer.name).expect("a name");
    assert_eq!(name.chars().count(), MAX_VIEWER_NAME_CHARS);
}

#[test]
fn gives_a_message_taken_back_into_the_box_whole_with_its_images() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    let long = "x".repeat(3000);
    harness.send("k1", &long).ok();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k2",
            json!({ "kind": "send", "text": "look", "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    let queue = harness.viewer().queue;
    assert_eq!(
        queue[0].text.chars().count(),
        2000,
        "the queue shows its start"
    );
    let back = harness.command(
        "k3",
        json!({ "kind": "unqueue", "entry": queue[0].id, "isBackToBox": true }),
    );
    assert_eq!(
        back.ok(),
        Some(ChatCommandResult::Withdrawn {
            text: long.clone(),
            images: Vec::new(),
        })
    );
    let photo = harness.command(
        "k4",
        json!({ "kind": "unqueue", "entry": queue[1].id, "isBackToBox": true }),
    );
    assert_eq!(
        photo.ok(),
        Some(ChatCommandResult::Withdrawn {
            text: "look".to_owned(),
            images: vec![image("p")],
        })
    );
    assert!(harness.viewer().queue.is_empty());
    let again = harness.command(
        "k3",
        json!({ "kind": "unqueue", "entry": queue[0].id, "isBackToBox": true }),
    );
    assert_eq!(
        again.ok(),
        Some(ChatCommandResult::Withdrawn {
            text: long,
            images: Vec::new(),
        }),
        "the same key gets the same answer"
    );
}

#[test]
fn takes_the_bridges_word_that_it_took_an_answer_for_a_card_still_waiting() {
    for (decision, expected) in [
        (
            "allow",
            json!({ "state": "answered", "by": "unknown", "answer": { "kind": "permission", "decision": "allow" } }),
        ),
        (
            "allow_session",
            json!({ "state": "answered", "answer": { "decision": "allowSession" } }),
        ),
        (
            "deny",
            json!({ "state": "answered", "answer": { "decision": "deny" } }),
        ),
        ("terminal", json!({ "state": "inTerminal" })),
    ] {
        let mut harness = Harness::started();
        harness.line(permission("3"));
        harness.line(
            json!({ "type": "answered", "id": "3", "decision": decision, "label": "Said so" }),
        );
        assert_matches(
            &harness.items()[0],
            json!({ "body": { "state": expected } }),
        );
        assert_eq!(harness.viewer().status.and_then(|status| status.need), None);
    }
    let mut own = Harness::started();
    own.line(permission("3"));
    own.command("k1", answer("request-3")).ok();
    let before = own.events.len();
    own.line(json!({ "type": "answered", "id": "3", "decision": "deny" }));
    assert_eq!(
        own.events.len(),
        before,
        "what this conversation wrote stays"
    );
    own.line(json!({ "type": "answered", "id": "9", "decision": "allow" }));
    assert_eq!(own.events.len(), before);
}

#[test]
fn reads_an_answered_question_and_plan_for_what_their_decision_says() {
    let question = json!({ "type": "permission", "id": "q", "kind": "question", "tool": "AskUserQuestion",
        "input": { "questions": [{ "question": "Which?", "header": "Pick", "multiSelect": false,
            "options": [{ "label": "A" }, { "label": "B" }] }] }, "canRemember": false });
    let plan = json!({ "type": "permission", "id": "p", "kind": "plan", "tool": "ExitPlanMode",
        "input": { "plan": "Do it" }, "canRemember": false });
    let mut harness = Harness::started();
    harness.lines(vec![
        question,
        plan,
        json!({ "type": "answered", "id": "q", "decision": "allow" }),
        json!({ "type": "answered", "id": "p", "decision": "deny" }),
    ]);
    assert_matches(
        &harness.items()[0],
        json!({ "body": { "state": { "state": "answered", "answer": { "kind": "question" } } } }),
    );
    assert_matches(
        &harness.items()[1],
        json!({ "body": { "state": { "state": "answered", "answer": { "kind": "plan", "decision": { "kind": "keepPlanning" } } } } }),
    );
}

#[test]
fn takes_back_words_that_open_with_a_path_and_a_command_after_a_restart() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "/w/notes.md have a look").ok();
    let mut waiting = harness.conversation.waiting();
    assert_eq!(waiting.len(), 1);
    // What a dialog turned away waits as well, whichever words it opens with.
    waiting.push(WaitingMessage {
        key: "k2".to_owned(),
        text: "/compact".to_owned(),
        images: Vec::new(),
        is_held: false,
    });
    let mut resumed = Harness::new();
    let effects = resumed
        .conversation
        .restore(support::at(resumed.now), waiting, None, false);
    resumed.events.extend(effects.events);
    let queue = resumed.viewer().queue;
    let texts: Vec<&str> = queue.iter().map(|entry| entry.text.as_str()).collect();
    assert_eq!(texts, ["/w/notes.md have a look", "/compact"]);
}

#[test]
fn a_crews_message_the_box_turned_away_goes_by_itself_after_a_restart_too() {
    let crew = || Config {
        person: PersonMessages::NextStep,
        ..support::config()
    };
    let mut harness = Harness::with(crew());
    harness.lines(vec![support::ready(), support::hello(), turn_start("t1")]);
    harness.send("k1", "one").ok();
    support::typing::filled(&mut harness, Some("draft"));
    let waiting = harness.conversation.waiting();
    assert!(!waiting[0].is_held, "it tries again in a moment");
    let mut resumed = Harness::with(crew());
    let effects = resumed
        .conversation
        .restore(support::at(resumed.now), waiting, None, false);
    resumed.events.extend(effects.events);
    resumed.lines(vec![support::ready(), support::hello()]);
    assert_eq!(resumed.sent("fill_prompt").len(), 1);
}

#[test]
fn a_message_sent_again_after_a_restart_waits_once() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    let waiting = harness.conversation.waiting();
    let mut resumed = Harness::new();
    let effects = resumed
        .conversation
        .restore(support::at(resumed.now), waiting, None, false);
    resumed.events.extend(effects.events);
    assert_eq!(
        resumed.send("k2", "two").ok(),
        Some(ChatCommandResult::Queued { position: 2 }),
        "whoever sent it did not hear that it was taken"
    );
    assert_eq!(resumed.viewer().queue.len(), 2);
}

#[test]
fn keeps_a_message_for_a_restart_until_claude_codes_record_holds_it() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    let waiting = |harness: &Harness, is_held: bool| {
        let waiting = harness.conversation.waiting().into_iter();
        waiting
            .filter(|message| message.is_held == is_held)
            .map(|message| message.key)
            .collect::<Vec<_>>()
    };
    assert_eq!(waiting(&harness, false), ["k1", "k2"]);
    // From its Enter on it could go twice: it waits for the person.
    support::typing::filled(&mut harness, None);
    assert_eq!(waiting(&harness, false), ["k2"]);
    assert_eq!(waiting(&harness, true), ["k1"]);
    let read = json!({ "kind": "user_read", "text": "one" });
    harness.lines(vec![support::user("one"), support::event(read)]);
    assert_eq!(waiting(&harness, false), ["k2"]);
    assert!(waiting(&harness, true).is_empty(), "Claude Code has it");
}

#[test]
fn keeps_what_waits_for_a_restart_and_takes_it_back_to_send_once_free() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    let long = "y".repeat(2500);
    harness.send("k1", &long).ok();
    harness.send("k2", "two").ok();
    let waiting = harness.conversation.waiting();
    assert_eq!(
        waiting
            .iter()
            .map(|message| (message.key.as_str(), message.text.len()))
            .collect::<Vec<_>>(),
        [("k1", 2500), ("k2", 3)]
    );
    harness.fact(Fact::ProgramExited { is_failure: false });
    let mut resumed = Harness::new();
    let mut given = waiting;
    given.push(WaitingMessage {
        key: "bad key!".to_owned(),
        text: "x".to_owned(),
        images: Vec::new(),
        is_held: false,
    });
    let effects = resumed
        .conversation
        .restore(support::at(resumed.now), given, None, true);
    resumed.events.extend(effects.events);
    assert_eq!(resumed.viewer().queue.len(), 2, "a bad key never waits");
    assert!(resumed.conversation.has_unseen_end());
    assert!(
        resumed.sent("fill_prompt").is_empty(),
        "not before the session is ready"
    );
    resumed.lines(vec![support::ready(), support::hello()]);
    let fills = resumed.sent("fill_prompt");
    assert_eq!(fills.len(), 1);
    assert!(
        fills[0]["text"]
            .as_str()
            .is_some_and(|text| text.starts_with(&long))
    );
}

/// What was going in comes back on top of a full queue.
#[test]
fn takes_back_more_than_a_send_may_queue() {
    let mut harness = Harness::started();
    harness.send("going", "going").ok();
    for index in 0..MAX_QUEUE {
        let key = format!("k{index}");
        assert!(harness.send(&key, &format!("m{index}")).is_ok(), "{key}");
    }
    let waiting = harness.conversation.waiting();
    assert_eq!(waiting.len(), MAX_QUEUE + 1);

    let mut resumed = Harness::new();
    let now = support::at(resumed.now);
    let effects = resumed.conversation.restore(now, waiting, None, false);
    resumed.events.extend(effects.events);
    let queue = resumed.viewer().queue;
    assert_eq!(queue.len(), MAX_QUEUE + 1);
    let last = queue.last().map(|entry| entry.text.as_str());
    assert_eq!(last, Some("m19"), "none is left out");
    let refused = resumed.send("more", "one too many");
    assert!(
        matches!(refused, Err(CommandRefused::Busy(CannotSend::QueueFull))),
        "{refused:?}"
    );
}
