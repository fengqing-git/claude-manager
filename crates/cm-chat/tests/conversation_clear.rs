//! Between `/clear` and the first turn after it, which names the conversation that goes on: those
//! who watch see what becomes of their messages as they would without `/clear`, and the
//! conversation that was cleared stays as it was.

mod support;

use cm_chat::conversation::{Fact, Input, PersonMessages};
use cm_chat_proto::{
    CardState, ChatEventBody, ChatItem, ChatOpened, ChatStatus, ItemBody, OpenChat, QueuedMessage,
    notice,
};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::{Value, json};
use support::own::{self, OWN};
use support::typing::{ELSE, TerminalBox, filled, idle, not_started, queue_texts, queued};
use support::{
    Harness, NEXT_SESSION, SESSION, Viewer, at, chat_ref, event, turn_end, turn_start, user,
};

fn clear() -> Value {
    event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }))
}

/// The next conversation's first turn, which names it.
fn names(turn: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": turn, "session": NEXT_SESSION }))
}

/// A conversation where something was said, and that is idle.
fn spoken(person: PersonMessages) -> Harness {
    let mut harness = idle(person);
    harness.lines(vec![
        user("before"),
        turn_start("t1"),
        turn_end("t1", "answer"),
    ]);
    harness
}

fn cleared() -> Harness {
    let mut harness = spoken(PersonMessages::AfterTurn);
    harness.line(clear());
    harness
}

/// What the person sees of what they sent: the notices, the queue, and how it stands.
fn seen(viewer: &Viewer) -> (Vec<(String, ItemBody)>, Vec<QueuedMessage>, ChatStatus) {
    let notices = viewer
        .ordered()
        .into_iter()
        .filter(|item| matches!(item.body, ItemBody::Notice { .. }))
        .map(|item| (item.id.clone(), item.body.clone()))
        .collect();
    let status = viewer.status.clone().expect("a status");
    (notices, viewer.queue.clone(), status)
}

fn notices(harness: &Harness) -> Vec<String> {
    let codes = harness
        .items()
        .into_iter()
        .filter_map(|item| match item.body {
            ItemBody::Notice { code, .. } => Some(code),
            _ => None,
        });
    codes.collect()
}

fn opened_anew(harness: &mut Harness) -> Viewer {
    let request = OpenChat {
        chat: harness.conversation.chat().clone(),
        epoch: None,
        after: None,
    };
    let (opened, _) = harness.conversation.open(at(harness.now), &request);
    let ChatOpened::Snapshot(snapshot) = opened else {
        panic!("a snapshot: {opened:?}");
    };
    Viewer::from_snapshot(&snapshot)
}

fn items_of(viewer: &Viewer) -> Vec<ChatItem> {
    viewer.ordered().into_iter().cloned().collect()
}

#[test]
fn a_message_a_draft_keeps_out_is_seen_to_wait_at_once() {
    let mut harness = cleared();
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
    assert_eq!(notices(&harness), [notice::SUBMIT_BLOCKED]);
}

#[test]
fn a_message_no_turn_comes_of_is_said_not_to_have_started() {
    let mut harness = cleared();
    let mut terminal = TerminalBox::holding(&harness, "");
    harness.send("k1", "one").ok();
    terminal.pass(&mut harness, 180_000);
    assert_eq!(not_started(&harness), 1);
}

#[test]
fn it_is_seen_to_work_on_a_message_and_what_waits_behind_it() {
    let mut harness = cleared();
    harness.send("k1", "one").ok();
    assert_eq!(
        support::typing::state(&harness),
        cm_chat_proto::ConversationState::Replying
    );
    harness.send("k2", "two").ok();
    assert_eq!(queue_texts(&harness), [queued("two")]);
    let entry = harness.viewer().queue[0].id.clone();
    harness
        .command("k3", json!({ "kind": "unqueue", "entry": entry }))
        .ok();
    assert_eq!(queue_texts(&harness), []);
}

#[test]
fn everything_is_seen_as_without_clear() {
    for person in [
        PersonMessages::AfterTurn,
        PersonMessages::NextStep,
        PersonMessages::AtOnce,
    ] {
        let mut plain = spoken(person);
        let mut after = spoken(person);
        after.line(clear());
        let steps: [&dyn Fn(&mut Harness); 6] = [
            &|harness| drop(harness.send("k1", "one")),
            &|harness| drop(harness.send("k2", "two")),
            &|harness| filled(harness, ELSE),
            &|harness| harness.advance(90_000),
            &|harness| drop(harness.send("k3", "/cost")),
            &|harness| harness.advance(300_000),
        ];
        for (at, step) in steps.iter().enumerate() {
            step(&mut plain);
            step(&mut after);
            let (mut expected, mut found) = (seen(&plain.viewer()), seen(&after.viewer()));
            // Nothing of the turn before `/clear` is the next conversation's.
            for (_, _, status) in [&mut expected, &mut found] {
                status.turn_tokens = 0;
            }
            assert_eq!(found, expected, "{person:?}, step {at}");
        }
    }
}

#[test]
fn a_viewer_that_comes_meanwhile_sees_it_too() {
    let mut harness = cleared();
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    let fresh = opened_anew(&mut harness);
    assert_eq!(fresh.seen(), harness.viewer().seen());
    assert_eq!(fresh.queue.len(), 1);
}

#[test]
fn the_conversation_that_was_cleared_stays_as_it_was() {
    let mut harness = spoken(PersonMessages::AfterTurn);
    let before = harness.conversation.snapshot();
    harness.line(clear());
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
    harness.lines(vec![user("typed there"), names("t2")]);

    let (ended, events) = harness.cleared.pop().expect("the cleared conversation");
    assert!(harness.cleared.is_empty(), "one conversation goes on alone");
    let after = ended.snapshot();
    assert_eq!(after.items, before.items);
    assert_eq!(after.queue, before.queue);
    assert_eq!(after.status, before.status);
    assert_eq!(after.controls, before.controls);
    assert_eq!(
        events.last().map(|event| event.body.clone()),
        Some(ChatEventBody::Cleared {
            next: chat_ref(NEXT_SESSION)
        })
    );
    // What was seen meanwhile is the next conversation's.
    assert_eq!(notices(&harness), [notice::SUBMIT_BLOCKED]);
    assert_eq!(harness.kinds(), ["notice", "user"]);
    assert_eq!(queue_texts(&harness), [("one".to_owned(), true)]);
}

#[test]
fn a_second_clear_leaves_nothing_of_the_first() {
    let mut harness = cleared();
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    harness.line(clear());
    assert_eq!(
        queue_texts(&harness),
        [("one".to_owned(), true)],
        "what waits goes along"
    );
    let fresh = opened_anew(&mut harness);
    let is_notice = |item: &ChatItem| matches!(item.body, ItemBody::Notice { .. });
    assert!(
        !items_of(&fresh).iter().any(is_notice),
        "the notice went with what was cleared: {fresh:?}"
    );
    harness.line(names("t2"));
    assert_eq!(harness.cleared.len(), 1, "no empty conversation between");
    assert_eq!(notices(&harness), Vec::<String>::new());
    let (ended, _) = &harness.cleared[0];
    assert_eq!(ended.chat(), &chat_ref(SESSION));
}

#[test]
fn ended_before_it_was_named_it_keeps_what_was_seen() {
    let mut harness = cleared();
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    harness.fact(Fact::ProgramExited { is_failure: false });
    assert!(harness.conversation.is_ended());
    assert_eq!(notices(&harness), [notice::SUBMIT_BLOCKED]);
    assert_eq!(harness.viewer().queue.len(), 1);
    let fresh = opened_anew(&mut harness);
    let mut watched = harness.viewer().seen();
    watched.end = None;
    assert_eq!(fresh.seen(), watched);
    let mut ids: Vec<String> = harness.items().into_iter().map(|item| item.id).collect();
    let count = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), count, "each item has an id of its own");
}

fn own_card(items: &[ChatItem]) -> Option<CardState> {
    items.iter().find_map(|item| match &item.body {
        ItemBody::Card(card) if item.id == OWN => Some(card.state.clone()),
        _ => None,
    })
}

#[test]
fn a_card_is_settled_when_it_ended_before_it_was_named() {
    let mut harness = cleared();
    harness.input(Input::OwnCard(own::asking()));
    assert_eq!(own_card(&harness.items()), Some(CardState::Pending));
    harness.fact(Fact::ProgramExited { is_failure: true });
    assert!(harness.conversation.is_ended());
    assert_eq!(own_card(&harness.items()), Some(CardState::Cancelled));
}

#[test]
fn a_row_that_was_cleared_stays_though_one_of_its_id_comes_again() {
    let mut harness = spoken(PersonMessages::AfterTurn);
    harness.input(Input::OwnCard(own::asking()));
    harness.line(clear());
    harness.input(Input::OwnCard(own::asking()));
    assert_eq!(own_card(&harness.items()), Some(CardState::Cancelled));
    harness.line(names("t2"));
    let cleared = harness.cleared[0].0.snapshot().items;
    assert_eq!(own_card(&cleared), Some(CardState::Cancelled));
    assert_eq!(own_card(&harness.items()), Some(CardState::Pending));
}

#[test]
fn a_switch_right_after_clear_is_seen_under_way_and_over() {
    let mut harness = cleared();
    harness
        .command(
            "k1",
            json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }),
        )
        .expect("a switch into full access");
    let switching = |harness: &Harness| harness.viewer().controls.expect("controls").switching;
    assert!(switching(&harness).is_some());
    harness.fact(Fact::ProgramExited { is_failure: false });
    let mut hello = support::hello();
    hello["session"] = json!(NEXT_SESSION);
    harness.line(hello);
    let (_, events) = &harness.cleared[0];
    let mut old = Viewer::default();
    for event in events {
        old.apply(event);
    }
    assert_eq!(old.controls.expect("controls").switching, None);
}

/// The rows whose place in the log says that they are the next conversation's, by kind.
fn next_rows(harness: &Harness) -> Vec<&'static str> {
    let desktop = harness.conversation.chat_desktop();
    assert!(desktop.is_clearing);
    let from = desktop.next_from.expect("where the next one begins");
    let items = harness.items();
    let rows = items.iter().filter(|item| item.order >= from);
    rows.map(|item| support::kind_of(&item.body)).collect()
}

#[test]
fn the_desktop_is_told_which_rows_are_the_next_conversations() {
    let mut harness = spoken(PersonMessages::AfterTurn);
    assert_eq!(harness.conversation.chat_desktop().next_from, None);
    harness.line(clear());
    assert_eq!(next_rows(&harness), Vec::<&str>::new());
    harness.send("k1", "one").ok();
    filled(&mut harness, ELSE);
    assert_eq!(next_rows(&harness), ["notice"]);
    let revision = harness.conversation.desktop_revision();
    harness.line(clear());
    assert_ne!(harness.conversation.desktop_revision(), revision);
    assert_eq!(next_rows(&harness), Vec::<&str>::new());
    harness.line(names("t2"));
    let desktop = harness.conversation.chat_desktop();
    assert_eq!((desktop.is_clearing, desktop.next_from), (false, None));
}

#[derive(Debug, Clone)]
enum Step {
    Line(Value),
    Send(&'static str),
    Answer(bool),
    Exit,
    Wait(i64),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        3 => Just(Step::Line(clear())),
        1 => Just(Step::Line(names("t2"))),
        1 => Just(Step::Line(turn_start("t3"))),
        1 => Just(Step::Line(turn_end("t3", "answer"))),
        1 => Just(Step::Line(user("one"))),
        1 => Just(Step::Line(support::permission("7"))),
        4 => prop::sample::select(vec!["one", "two", "/cost"]).prop_map(Step::Send),
        4 => any::<bool>().prop_map(Step::Answer),
        1 => Just(Step::Exit),
        3 => prop::sample::select(vec![100i64, 5_000, 60_000]).prop_map(Step::Wait),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn who_watches_and_who_opens_it_anew_see_the_same(
        steps in prop::collection::vec(step(), 1..40)
    ) {
        let mut harness = spoken(PersonMessages::AfterTurn);
        for (index, step) in steps.iter().cloned().enumerate() {
            match step {
                Step::Line(line) => harness.line(line),
                Step::Send(text) => drop(harness.send(&format!("k{index}"), text)),
                Step::Answer(is_there) if !harness.sent("fill_prompt").is_empty() => {
                    filled(&mut harness, (!is_there).then_some("draft"));
                }
                Step::Answer(_) => {}
                Step::Exit => harness.fact(Fact::ProgramExited { is_failure: false }),
                Step::Wait(ms) => harness.advance(ms),
            }
            harness.flush();
            let fresh = opened_anew(&mut harness);
            let watched = harness.viewer();
            prop_assert_eq!(&fresh.queue, &watched.queue);
            prop_assert_eq!(&fresh.status, &watched.status);
            prop_assert_eq!(&fresh.controls, &watched.controls);
            // A second `/clear` takes the rows since the first back out of the log.
            for item in items_of(&fresh) {
                let held = watched.items.get(&item.id).map(|(item, _)| item);
                prop_assert!(Some(&item) == held, "{item:?}, {held:?} after {steps:?}");
            }
        }
    }
}
