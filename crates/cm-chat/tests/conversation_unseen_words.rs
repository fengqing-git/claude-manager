//! Words that were pasted without a word of the plugin may have gone since with an Enter of the
//! person's, and what the CLI asks in its terminal by then would take ours for a yes. None is
//! pressed while it asks, whoever tells of that, and what the CLI has is not entered again.

mod support;

use cm_chat::conversation::{Observation, PersonMessages, TerminalDialog};
use cm_chat::watch::ScreenFact;
use cm_chat_proto::{ItemBody, TerminalOption, TerminalPrompt, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{
    GONE, THERE, answer, answered, asked, enters, filled, free_for_picture, idle, kinds,
    not_started, queue_texts,
};
use support::{Harness, event, image, permission, turn_end, turn_start, user};

const WORDS: &str = "Check the login page";
/// The words as a paste.
const PASTED: &str = "\u{1b}[200~Check the login page\u{1b}[201~";
const EVERY: [PersonMessages; 3] = [
    PersonMessages::AfterTurn,
    PersonMessages::NextStep,
    PersonMessages::AtOnce,
];

/// The plugin said nothing of them for 25 seconds.
fn pasted(person: PersonMessages) -> Harness {
    let mut harness = idle(person);
    harness.send("k1", WORDS).ok();
    harness.advance(25_000);
    assert_eq!(harness.typed(), [PASTED]);
    harness
}

fn card_gone() -> Value {
    json!({ "type": "permission_cancel", "id": "7", "reason": "terminal" })
}

fn row(words: &str) -> Vec<Value> {
    let reference = "11111111-2222-4333-8444-555555555555";
    vec![
        event(json!({ "kind": "user_ref", "ref": reference, "text": words })),
        event(json!({ "kind": "user_read", "text": words })),
    ]
}

/// A question of the CLI's with its cursor on an option, or a view that has none.
fn shown(is_question: bool) -> Observation {
    let options = is_question.then(|| TerminalOption {
        number: 1,
        text: "Yes".to_owned(),
        is_selected: true,
    });
    Observation::Menu(Some(TerminalPrompt {
        title: "Bash command".to_owned(),
        options: options.into_iter().collect(),
    }))
}

fn reads_menu(harness: &Harness) -> bool {
    let interest = harness.conversation.screen_interest();
    interest.contains(ScreenFact::Menu)
}

/// What the conversation shows of the person's words, each with its pictures.
fn persons(harness: &Harness) -> Vec<(String, usize)> {
    let items = harness.items().into_iter();
    let words = items.filter_map(|item| match item.body {
        ItemBody::User { text, images, .. } => Some((text, images.len())),
        _ => None,
    });
    words.collect()
}

/// The person pressed Enter in the terminal, and Claude asks for a permission right after.
#[test]
fn what_the_person_entered_is_not_entered_again_nor_the_card_after_it_answered() {
    // Behind a draft of theirs too, and by the record alone.
    let told = [Some(WORDS), Some("Mine. Check the login page"), None];
    for (person, told) in EVERY.map(|person| told.map(|told| (person, told))).concat() {
        let mut harness = pasted(person);
        match told {
            Some(row) => harness.lines(vec![user(row), turn_start("t1")]),
            None => {
                harness.line(turn_start("t1"));
                harness.lines(row(WORDS));
            }
        }
        harness.line(permission("7"));
        harness.advance(60_000);
        assert_eq!(harness.typed(), [PASTED], "{person:?} {told:?}");
        harness.lines(vec![card_gone(), turn_end("t1", "answer")]);
        harness.advance(60_000);
        assert_eq!(harness.typed(), [PASTED], "{person:?} {told:?}");
        let shown = told.map(|row| (row.to_owned(), 0));
        assert_eq!(persons(&harness), Vec::from_iter(shown), "{person:?}");
        assert!(queue_texts(&harness).is_empty());
        assert_eq!(not_started(&harness), 0);
        // The next goes in as any does.
        harness.send("k2", "Two").ok();
        filled(&mut harness, GONE);
        filled(&mut harness, THERE);
        assert_eq!(harness.typed(), [PASTED, "\r"], "{person:?} {told:?}");
    }
}

/// The plugin put them there without a word of it, and they were entered before they were pasted.
#[test]
fn nor_is_what_only_the_plugin_put_there() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", WORDS).ok();
    harness.advance(6_000);
    answered(&mut harness, WORDS);
    harness.advance(60_000);
    assert!(harness.typed().is_empty());
    assert_eq!(persons(&harness), [(WORDS.to_owned(), 0)]);
}

#[test]
fn a_message_alike_that_went_before_is_not_taken_for_it() {
    let mut harness = idle(PersonMessages::AtOnce);
    harness.line(turn_start("t1"));
    harness.send("k1", WORDS).ok();
    filled(&mut harness, THERE);
    harness.send("k2", WORDS).ok();
    assert_eq!(asked(&harness).len(), 2, "the second is on its way in");
    harness.line(user(WORDS));
    harness.lines(row(WORDS));
    filled(&mut harness, THERE);
    assert_eq!(enters(&harness), 2);
}

/// Its record comes only as the next one, which says the same, goes in.
#[test]
fn nor_is_one_whose_record_is_late() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", WORDS).ok();
    filled(&mut harness, THERE);
    answered(&mut harness, WORDS);
    harness.send("k2", WORDS).ok();
    harness.lines(row(WORDS));
    filled(&mut harness, THERE);
    assert_eq!(enters(&harness), 2);
}

#[test]
fn nor_are_short_words_that_end_what_the_person_typed_themselves() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "yes").ok();
    harness.advance(6_000);
    answered(&mut harness, "I would say yes");
    filled(&mut harness, THERE);
    assert_eq!(harness.typed(), ["\r"]);
}

/// The person's own message has its turn, and Claude reads what they entered after it there.
#[test]
fn what_the_person_entered_in_a_turn_is_not_waited_for_after_it() {
    let mut harness = pasted(PersonMessages::AfterTurn);
    harness.lines(vec![user("mine"), turn_start("t1"), user(WORDS)]);
    harness.line(turn_end("t1", "answer"));
    let before = asked(&harness).len();
    harness.advance(60_000);
    assert_eq!(harness.typed(), [PASTED]);
    assert_eq!(asked(&harness).len(), before);
    assert_eq!(not_started(&harness), 0);
}

#[test]
fn words_that_only_quote_it_are_not_taken_for_it() {
    let mut harness = pasted(PersonMessages::AtOnce);
    harness.line(user("Check the login page, I said, and then the logout"));
    harness.advance(5_100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
}

#[test]
fn nothing_is_entered_while_a_card_waits_and_the_box_is_looked_at_anew_after_it() {
    for found in [Some(THERE), Some(GONE), None] {
        let mut harness = idle(PersonMessages::NextStep);
        harness.line(turn_start("t1"));
        harness.next_step("news", WORDS).ok();
        harness.advance(25_000);
        harness.line(permission("7"));
        let before = asked(&harness).len();
        harness.advance(600_000);
        assert_eq!(harness.typed(), [PASTED]);
        assert_eq!(asked(&harness).len(), before, "nobody looks under a card");
        harness.line(card_gone());
        harness.advance(5_000);
        assert_eq!(asked(&harness).len(), before + 1);
        assert_eq!(harness.typed(), [PASTED]);
        match found {
            Some(refusal) => answer(&mut harness, before, refusal),
            None => harness.advance(5_000),
        }
        if found == Some(GONE) {
            assert_eq!(kinds(&harness).last(), Some(&"fill"));
            answer(&mut harness, before + 1, THERE);
        }
        harness.advance(100);
        assert_eq!(harness.typed(), [PASTED, "\r"], "{found:?}");
    }
}

/// What it was asked before the card came tells nothing, and is no reason to wait longer.
#[test]
fn an_answer_that_comes_under_the_card_is_let_go() {
    let mut harness = pasted(PersonMessages::AfterTurn);
    harness.line(permission("7"));
    harness.advance(5_000);
    answer(&mut harness, 1, THERE);
    harness.advance(60_000);
    assert_eq!(harness.typed(), [PASTED]);
    answer(&mut harness, 2, THERE);
    harness.line(card_gone());
    harness.advance(5_000);
    assert_eq!(asked(&harness).len(), 7);
    answer(&mut harness, 6, THERE);
    harness.advance(100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
}

/// A plugin that says nothing tells of no card either.
#[test]
fn a_question_that_only_the_screen_shows_is_not_answered() {
    for person in EVERY {
        let mut harness = pasted(person);
        assert!(reads_menu(&harness));
        harness.screen(shown(true));
        harness.advance(60_000);
        assert_eq!(harness.typed(), [PASTED], "{person:?}");
        harness.screen(Observation::Menu(None));
        harness.advance(10_000);
        assert_eq!(harness.typed(), [PASTED], "looked for anew: {person:?}");
        harness.advance(100);
        assert_eq!(harness.typed(), [PASTED, "\r"], "{person:?}");
        assert!(!reads_menu(&harness));
    }
}

/// A dialog of a change of the model's, say, or a menu that was open before the words came.
#[test]
fn nor_is_one_of_the_clis_own() {
    let mut harness = pasted(PersonMessages::AfterTurn);
    let dialog = TerminalDialog {
        title: "Change effort level?".to_owned(),
        options: Vec::new(),
    };
    harness.screen(Observation::Dialog(Some(dialog)));
    harness.advance(60_000);
    assert_eq!(harness.typed(), [PASTED]);
    harness.screen(Observation::Dialog(None));
    harness.advance(10_100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);

    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "One").ok();
    filled(&mut harness, Some("dialog"));
    harness.screen(shown(true));
    harness.send("k2", WORDS).ok();
    harness.advance(120_000);
    assert_eq!((harness.typed().len(), enters(&harness)), (1, 0));
    harness.screen(Observation::Menu(None));
    harness.advance(10_100);
    assert_eq!((harness.typed().len(), enters(&harness)), (2, 1));
}

/// Such as the transcript, where an Enter does nothing.
#[test]
fn a_view_without_a_choice_holds_nothing_up() {
    let mut harness = pasted(PersonMessages::AfterTurn);
    harness.screen(shown(false));
    harness.advance(5_100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
}

/// The plugin is known to say nothing: the words are pasted at once, and entered right after.
#[test]
fn nor_does_a_message_pasted_at_once_answer_it() {
    let mut harness = pasted(PersonMessages::AfterTurn);
    harness.advance(5_100);
    answered(&mut harness, WORDS);
    harness.send("k2", "Two").ok();
    harness.advance(5_000);
    let typed = harness.typed();
    assert_eq!(typed.len(), 3, "{typed:?}");
    harness.screen(shown(true));
    harness.advance(60_000);
    assert_eq!(harness.typed(), typed);
    harness.screen(Observation::Menu(None));
    harness.advance(10_100);
    assert_eq!(enters(&harness), 2);
}

#[test]
fn a_picture_is_shown_once_with_words_that_had_to_wait_for_a_card() {
    let mut harness = idle(PersonMessages::AfterTurn);
    let action = json!({ "kind": "send", "text": WORDS, "images": ["p"] });
    harness
        .command_from(ViewerKind::Desktop, "k1", action, vec![image("p")])
        .ok();
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    // Within the moment before the Enter.
    harness.advance(30_000);
    harness.line(permission("7"));
    harness.advance(60_000);
    assert_eq!(enters(&harness), 0);
    harness.line(card_gone());
    harness.advance(10_100);
    assert_eq!(enters(&harness), 1);
    let with_picture = |words: &str| {
        event(json!({ "kind": "user", "text": words, "origin": "composer", "images": 1 }))
    };
    harness.lines(vec![with_picture(WORDS), turn_start("t1")]);
    harness.lines(vec![
        turn_end("t1", "answer"),
        with_picture("from the terminal"),
    ]);
    let shown = [(WORDS.to_owned(), 1), ("from the terminal".to_owned(), 0)];
    assert_eq!(persons(&harness), shown);
}
