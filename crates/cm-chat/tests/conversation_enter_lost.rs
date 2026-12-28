//! An Enter the CLI says nothing of, and the words that stand in the box still, as while the
//! terminal shows its transcript: they are entered again. (Those that are gone from there:
//! `conversation_words_gone.rs`.)

mod support;

use cm_chat::conversation::{PersonMessages, Request};
use cm_chat_proto::{ItemBody, ViewerKind, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{
    ELSE, GONE, THERE, UNANSWERED_MS, answer, answered, asked, enters, filled, fills,
    free_for_picture, idle, kinds, looked, not_started, queue_texts, queued, sent_with_picture,
    untaken,
};
use support::{Harness, event, image, matches, text, turn_end, turn_start, user};

const ESC: &str = "\u{1b}";
const CREWS: [PersonMessages; 2] = [PersonMessages::NextStep, PersonMessages::AtOnce];

/// The daemon's `one`, entered while no turn ran in a crew's conversation.
fn entered_in(person: PersonMessages) -> Harness {
    let mut harness = idle(person);
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness
}

/// `one` of the person's, entered in a conversation of theirs.
fn entered_by_the_person() -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    harness
}

/// The words stand there and an Esc is to come: the plugin looks once more, right away.
fn looked_twice(harness: &mut Harness, ms: i64) {
    looked(harness, ms, THERE);
    let last = asked(harness).len() - 1;
    answer(harness, last, THERE);
}

fn blocked(harness: &Harness) -> usize {
    let is_told = |body: &ItemBody| matches!(body, ItemBody::Notice { code, .. } if code == notice::SUBMIT_BLOCKED);
    let items = harness.items();
    items.iter().filter(|item| is_told(&item.body)).count()
}

#[test]
fn words_that_stand_in_the_box_are_entered_again() {
    let mut harness = entered_by_the_person();
    harness.advance(4_999);
    assert_eq!(kinds(&harness), ["fill"]);
    looked(&mut harness, 1, THERE);
    let look = asked(&harness).pop().expect("a look");
    assert!(
        matches(
            &look,
            &json!({ "text": "one ", "mode": "replace", "over": "one" })
        ),
        "{look}"
    );
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r", "\r"]);
    answered(&mut harness, "one");
    harness.advance(120_000);
    assert_eq!(harness.typed(), ["\r", "\r"], "it did");
    assert_eq!(kinds(&harness), ["fill", "look"]);
    assert_eq!(not_started(&harness), 0);
}

/// It closes the screen that took the Enter, and the CLI draws its box anew.
#[test]
fn the_next_time_an_esc_goes_ahead() {
    let mut harness = entered_by_the_person();
    looked(&mut harness, 5_000, THERE);
    harness.advance(100);
    looked(&mut harness, 2_000, THERE);
    // That may be as old as the Enter, in a CLI that stood still: an Esc would stop its turn.
    assert_eq!(harness.typed(), ["\r", "\r"]);
    answer(&mut harness, 3, THERE);
    assert_eq!(harness.typed(), ["\r", "\r", ESC]);
    harness.advance(599);
    assert_eq!(harness.typed(), ["\r", "\r", ESC]);
    harness.advance(1);
    assert_eq!(harness.typed(), ["\r", "\r", ESC, "\r"]);
    answered(&mut harness, "one");
    harness.advance(120_000);
    assert_eq!(enters(&harness), 3);
    assert_eq!(not_started(&harness), 0);
}

/// The Enter was carried out behind the look.
#[test]
fn no_esc_stops_the_turn_that_began_after_all() {
    for person in [
        PersonMessages::AfterTurn,
        PersonMessages::NextStep,
        PersonMessages::AtOnce,
    ] {
        let mut harness = idle(person);
        harness.send("k1", "one").ok();
        filled(&mut harness, THERE);
        looked(&mut harness, 5_000, THERE);
        harness.advance(100);
        looked(&mut harness, 2_000, THERE);
        answer(&mut harness, 3, GONE);
        answered(&mut harness, "one");
        harness.advance(600_000);
        assert_eq!(harness.typed(), ["\r", "\r"], "{person:?}");
        assert_eq!(not_started(&harness), 0);
    }
}

#[test]
fn the_person_is_told_once_when_nothing_moves_their_words() {
    let mut harness = entered_by_the_person();
    looked(&mut harness, 5_000, THERE);
    harness.advance(100);
    looked_twice(&mut harness, 2_000);
    harness.advance(600);
    looked(&mut harness, 2_000, THERE);
    // Twenty seconds after the last.
    harness.advance(17_999);
    assert_eq!(not_started(&harness), 0);
    harness.advance(1);
    assert_eq!(not_started(&harness), 1);
    harness.advance(120_000);
    assert_eq!(not_started(&harness), 1);
    assert_eq!(harness.typed(), ["\r", "\r", ESC, "\r"]);
    assert_eq!(kinds(&harness), ["fill", "look", "look", "look", "look"]);
}

/// An Esc would stop the turn.
#[test]
fn during_a_turn_enter_comes_alone_and_an_esc_only_once_it_is_over() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    for (wait, count) in [(5_000, 2), (2_000, 3), (2_000, 4), (10_000, 5)] {
        looked(&mut harness, wait, THERE);
        harness.advance(100);
        assert_eq!(harness.typed(), vec!["\r"; count]);
    }
    harness.line(turn_end("t1", "answer"));
    looked(&mut harness, 2_000, THERE);
    harness.advance(100);
    looked_twice(&mut harness, 2_000);
    harness.advance(600);
    assert_eq!(harness.typed()[5..], ["\r", ESC, "\r"]);
    answered(&mut harness, "one");
    harness.advance(120_000);
    assert_eq!(enters(&harness), 7);
}

/// Nobody may look there: for as long as the words stand in the box, ever more seldom.
#[test]
fn a_crews_words_are_entered_until_the_cli_tells_of_them() {
    for person in CREWS {
        let mut harness = entered_in(person);
        looked(&mut harness, 5_000, THERE);
        harness.advance(100);
        for wait in [2_000, 2_000, 10_000, 20_000, 40_000, 40_000, 40_000] {
            looked_twice(&mut harness, wait);
            harness.advance(600);
        }
        assert_eq!(enters(&harness), 9, "{person:?}");
        assert!(queue_texts(&harness).is_empty());
        // What came meanwhile follows once it went.
        harness.next_step("d2", "two").ok();
        answered(&mut harness, "one");
        assert_eq!(asked(&harness).last().expect("a fill")["text"], "two ");
        filled(&mut harness, THERE);
        answered(&mut harness, "two");
        harness.advance(120_000);
        assert_eq!(enters(&harness), 10, "{person:?}");
    }
}

/// What the box holds are the daemon's own words, no draft of the person's: they are looked for
/// at once, and what follows is not in their way meanwhile.
#[test]
fn the_next_message_waits_unsaid_for_the_enter_before_it() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.advance(900);
    harness.next_step("d2", "two").ok();
    answer(&mut harness, 1, ELSE);
    // The CLI has its time to see that Enter.
    harness.advance(1_099);
    assert_eq!(kinds(&harness), ["fill", "fill"]);
    looked(&mut harness, 1, THERE);
    harness.advance(100);
    looked(&mut harness, 2_000, THERE);
    harness.advance(100);
    assert_eq!(enters(&harness), 3);
    assert_eq!(queue_texts(&harness), [queued("two")]);
    harness.line(user("one"));
    assert_eq!(kinds(&harness), ["fill", "fill", "look", "look", "fill"]);
    filled(&mut harness, THERE);
    harness.line(user("two"));
    harness.advance(60_000);
    assert_eq!(enters(&harness), 4);
    assert_eq!(blocked(&harness), 0);
}

/// The Enter did nothing, and what the plugin says of the box is lost: nothing waits for that for
/// ever. Pasted behind them, the next words go along with one Enter.
#[test]
fn the_next_message_goes_once_nobody_says_whether_the_first_stands_there() {
    // The CLI takes out what nobody sees.
    for next in ["two", "tw\u{200b}o"] {
        let mut harness = idle(PersonMessages::NextStep);
        harness.next_step("d1", "one").ok();
        filled(&mut harness, THERE);
        harness.advance(21_000);
        harness.next_step("d2", next).ok();
        let last = asked(&harness).len() - 1;
        answer(&mut harness, last, ELSE);
        assert_eq!(queue_texts(&harness), [queued(next)]);
        harness.advance(60_000);
        let paste = format!("\u{1b}[200~{next}\u{1b}[201~");
        assert_eq!(harness.typed(), ["\r", paste.as_str(), "\r"]);
        answered(&mut harness, "one two");
        harness.advance(600_000);
        assert_eq!(enters(&harness), 2);
        assert!(untaken(&harness).is_empty());
    }
}

/// It answers again, about the next one: the first is looked for once more, ahead of that.
#[test]
fn a_plugin_that_answers_again_is_asked_after_the_first_words_first() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.advance(40_000);
    harness.next_step("d2", "two").ok();
    assert_eq!(kinds(&harness).last(), Some(&"empty"), "it was silent");
    let last = asked(&harness).len() - 1;
    answer(&mut harness, last, ELSE);
    assert_eq!(blocked(&harness), 0);
    looked(&mut harness, 100, THERE);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r", "\r"]);
    answered(&mut harness, "one");
    assert_eq!(fills(&harness), ["one", "two"]);
    filled(&mut harness, THERE);
    answered(&mut harness, "two");
    harness.advance(600_000);
    assert_eq!(enters(&harness), 3);
}

/// A picture's path is pasted, whatever the box holds: it would end up behind those words.
#[test]
fn a_picture_waits_for_the_enter_before_it_in_any_case() {
    let mut harness = idle(PersonMessages::AtOnce);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    let action = json!({ "kind": "send", "text": "look", "images": ["p"] });
    harness
        .command_from(ViewerKind::Desktop, "k1", action, vec![image("p")])
        .ok();
    let is_saving = |harness: &Harness| matches!(harness.requests.last(), Some(Request::SaveImage { image }) if image == "p");
    assert!(!is_saving(&harness));
    assert_eq!(kinds(&harness), ["fill"], "nor is the box looked at for it");
    harness.line(user("one"));
    free_for_picture(&mut harness);
    assert!(is_saving(&harness));
}

/// Its words will not move for now: what follows says why it waits.
#[test]
fn the_next_message_waits_no_longer_than_it_helps() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.next_step("d2", "two").ok();
    answer(&mut harness, 1, ELSE);
    for _ in 0..3 {
        looked(&mut harness, 2_000, THERE);
        harness.advance(100);
    }
    assert_eq!(enters(&harness), 4);
    while blocked(&harness) == 0 {
        let last = asked(&harness).pop().expect("a fill");
        assert_eq!(last["text"], "two ");
        filled(&mut harness, ELSE);
        harness.advance(300);
    }
    assert_eq!(queue_texts(&harness), [("two".to_owned(), true)]);
}

/// What the daemon asks: a turn that begins with something else has not read them.
#[test]
fn words_known_to_stand_in_the_box_are_not_taken() {
    let mut harness = entered_in(PersonMessages::AtOnce);
    assert!(untaken(&harness).is_empty(), "as far as anyone knows");
    looked(&mut harness, 5_000, THERE);
    assert_eq!(untaken(&harness), ["d1"]);
    harness.advance(100);
    harness.line(turn_start("task"));
    assert_eq!(untaken(&harness), ["d1"]);
    harness.line(user("one"));
    assert!(untaken(&harness).is_empty());
}

#[test]
fn a_menu_that_took_the_enter_is_shown_and_then_the_words_go() {
    let mut harness = entered_by_the_person();
    assert!(harness.conversation.menu_since().is_none());
    looked(&mut harness, 5_000, Some("dialog"));
    assert!(harness.conversation.menu_since().is_some());
    harness
        .desktop_command("c1", json!({ "kind": "closeMenu" }))
        .ok();
    looked(&mut harness, 5_000, THERE);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r", ESC, "\r"]);
}

#[test]
fn nothing_is_pressed_for_a_message_the_person_stopped() {
    let mut harness = entered_by_the_person();
    looked(&mut harness, 5_000, THERE);
    harness.command("s1", json!({ "kind": "stop" })).ok();
    harness.advance(120_000);
    assert_eq!(harness.typed(), ["\r"]);
    assert_eq!(kinds(&harness), ["fill", "look"]);
}

#[test]
fn nothing_is_looked_for_once_it_is_told_of_or_turned_away() {
    let told: [Value; 4] = [
        user("one"),
        // As a plugin of the person's changed it.
        user("ONE, please"),
        event(json!({ "kind": "user_read", "text": "one" })),
        event(json!({ "kind": "notice", "code": "submit_failed", "detail": "held" })),
    ];
    for line in told {
        for person in CREWS {
            let mut harness = entered_in(person);
            harness.line(line.clone());
            harness.advance(120_000);
            assert_eq!(kinds(&harness), ["fill"], "{line}");
            assert_eq!(harness.typed(), ["\r"], "{line}");
        }
    }
}

/// Of a command the CLI tells in other ways, or not at all.
#[test]
fn a_command_is_not_looked_for() {
    let mut harness = Harness::started();
    harness.send("c1", "/cost").ok();
    filled(&mut harness, THERE);
    harness.advance(120_000);
    assert_eq!(kinds(&harness), ["fill"]);
}

/// It went in without the plugin, which says at last that the words stand there.
#[test]
fn a_plugin_that_said_nothing_is_asked_ever_more_seldom() {
    for person in CREWS {
        let mut harness = idle(person);
        harness.next_step("d1", "one").ok();
        harness.advance(UNANSWERED_MS);
        assert_eq!(enters(&harness), 1);
        let before = asked(&harness).len();
        for (ms, count) in [(30_000, 6), (30_000, 8), (10_800_000, 13)] {
            harness.advance(ms);
            assert_eq!(asked(&harness).len(), before + count, "after {ms} ms more");
        }
        answer(&mut harness, before, THERE);
        harness.advance(100);
        assert_eq!(enters(&harness), 2);
        harness.next_step("d2", "two").ok();
        answered(&mut harness, "one");
        assert_eq!(*kinds(&harness).last().expect("asked"), "empty");
        filled(&mut harness, Some("absent"));
        assert_eq!(fills(&harness), ["one", "two"]);
    }
}

/// A step that begins after the Enter would have read them, had it done anything.
#[test]
fn a_leads_turn_that_goes_on_has_not_read_what_stands_in_the_box() {
    let mut harness = idle(PersonMessages::AtOnce);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    let step = event(json!({ "kind": "step", "model": "claude-opus-5-6", "effort": null }));
    harness.lines(vec![step, text("t1", "b", "On it.")]);
    looked(&mut harness, 5_000, THERE);
    harness.advance(100);
    assert_eq!(enters(&harness), 2);
    harness.line(turn_end("t1", "answer"));
    looked(&mut harness, 2_000, THERE);
    harness.advance(100);
    assert_eq!(enters(&harness), 3);
    answered(&mut harness, "one");
    harness.advance(120_000);
    assert_eq!(enters(&harness), 3);
}

/// Nor has one that began before the Enter that did it.
#[test]
fn a_step_that_began_before_the_second_enter_has_not_read_them() {
    let mut harness = idle(PersonMessages::AtOnce);
    let step = event(json!({ "kind": "step", "model": "claude-opus-5-6", "effort": null }));
    harness.lines(vec![turn_start("t1"), step.clone()]);
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.lines(vec![text("t1", "a", "Well."), step.clone()]);
    looked(&mut harness, 5_000, THERE);
    harness.advance(100);
    harness.lines(vec![user("one"), text("t1", "b", "On it.")]);
    assert_eq!(untaken(&harness), ["d1"]);
    harness.lines(vec![step, text("t1", "c", "And that.")]);
    assert!(untaken(&harness).is_empty());
}

/// The CLI has a prompt already whose turn is slow to begin, as the person's hooks run first: an
/// Esc would stop that one.
#[test]
fn no_esc_stops_a_turn_that_is_about_to_begin() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.line(user("one"));
    harness.advance(20_500);
    harness.next_step("d2", "two").ok();
    filled(&mut harness, THERE);
    looked(&mut harness, 5_000, THERE);
    harness.advance(100);
    for wait in [2_000, 2_000, 10_000] {
        looked(&mut harness, wait, THERE);
        harness.advance(100);
    }
    assert_eq!(harness.typed(), ["\r"; 6]);
    harness.lines(vec![turn_start("t1"), user("two")]);
    harness.advance(600_000);
    assert_eq!(enters(&harness), 6);
}

/// What the turn's end left unread is looked for once, not from two sides.
#[test]
fn what_a_leads_turn_did_not_read_is_entered_once_after_it() {
    let mut harness = idle(PersonMessages::AtOnce);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.advance(1_000);
    harness.line(turn_end("t1", "answer"));
    looked(&mut harness, 1_500, THERE);
    harness.advance(100);
    assert_eq!(enters(&harness), 2);
    answered(&mut harness, "one");
    harness.advance(120_000);
    assert_eq!((enters(&harness), asked(&harness).len()), (2, 2));
}

#[test]
fn a_message_with_a_picture_is_entered_again_as_it_stands() {
    let mut harness = sent_with_picture(PersonMessages::AfterTurn);
    looked(&mut harness, 5_000, THERE);
    let look = asked(&harness).pop().expect("a look");
    assert!(
        matches(&look, &json!({ "mode": "append", "over": "look" })),
        "{look}"
    );
    harness.advance(100);
    assert_eq!(enters(&harness), 2);
}
