//! A plugin that is slow to say what became of a message's words, as in a Linux with too much to
//! do, whose answer is lost, or that is gone. The words go in once: never twice beside an answer
//! that was only late, never not at all, and none of them stays in the box in the next one's way.

mod support;

use cm_chat::conversation::{Config, Observation, PersonMessages};
use cm_chat_proto::{PermissionModeId, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{
    ELSE, GONE, THERE, answer, asked, enters, fills, free_for_picture, kinds, queue_texts,
};
use support::{
    Harness, assert_matches, config, event, hello, image, matches, permission, ready, turn_end,
    turn_start, user,
};

const WORDS: &str = "Check the login page";
/// The words as a paste.
const PASTED: &str = "\u{1b}[200~Check the login page\u{1b}[201~";

/// The last thing it was asked is like `expected`.
fn assert_asked(harness: &Harness, expected: &Value) {
    let last = asked(harness).pop().expect("a question");
    assert!(matches(&last, expected), "{last} is not like {expected}");
}

fn sent() -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", WORDS).ok();
    harness
}

/// The CLI has `words`, and their turn goes by.
fn answered(harness: &mut Harness, words: &str) {
    harness.lines(vec![
        user(words),
        turn_start("t1"),
        turn_end("t1", "answer"),
    ]);
}

/// A task's or a goal's conversation in the middle of a turn, which takes messages at its next step.
fn working(person: PersonMessages) -> Harness {
    let mut harness = Harness::with(Config { person, ..config() });
    harness.lines(vec![ready(), hello(), turn_start("t1")]);
    harness
}

#[test]
fn an_answer_that_is_only_late_enters_the_words_once() {
    for wait in [1_000, 5_000, 6_000, 20_000, 24_900] {
        let mut harness = sent();
        harness.advance(wait);
        answer(&mut harness, 0, None);
        harness.advance(100);
        assert_eq!(harness.typed(), ["\r"], "after {wait} ms");
        // What it was asked meanwhile it says of an emptied box.
        for look in 1..asked(&harness).len() {
            answer(&mut harness, look, Some("absent"));
        }
        answered(&mut harness, WORDS);
        harness.advance(60_000);
        assert_eq!(harness.typed(), ["\r"], "after {wait} ms");
    }
}

#[test]
fn a_lost_answer_is_asked_for_again_and_the_words_are_entered_as_they_stand() {
    let mut harness = sent();
    harness.advance(5_000);
    assert_eq!(kinds(&harness), ["fill", "look"]);
    assert_eq!(asked(&harness)[1]["over"], WORDS);
    answer(&mut harness, 1, None);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r"]);
    answered(&mut harness, WORDS);
    // The fill may have come after all: the box is emptied before the next message.
    harness.send("k2", "Two").ok();
    assert_eq!(kinds(&harness), ["fill", "look", "empty"]);
    answer(&mut harness, 2, Some("absent"));
    answer(&mut harness, 3, None);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r", "\r"]);
}

/// One that writes the words anew when it is asked whether they are there, as it did once.
#[test]
fn words_a_look_put_back_after_the_enter_leave_the_box() {
    let mut harness = sent();
    harness.advance(6_000);
    answer(&mut harness, 0, None);
    harness.advance(100);
    answer(&mut harness, 1, None);
    assert_eq!(kinds(&harness), ["fill", "look"]);
    harness.line(user(WORDS));
    assert_asked(&harness, &json!({ "text": " ", "over": WORDS }));
}

/// A paste is lost while the terminal shows a view over the box. The plugin fills it all the same.
#[test]
fn words_that_never_got_there_are_asked_for_anew() {
    let mut harness = sent();
    harness.advance(5_000);
    answer(&mut harness, 1, Some("absent"));
    assert_eq!(kinds(&harness), ["fill", "look", "fill"]);
    assert_eq!(asked(&harness)[2]["text"], format!("{WORDS} "));
    assert!(harness.typed().is_empty());
    answer(&mut harness, 2, None);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r"]);
}

/// What was asked for first hung, and the look behind it did not wait for that.
#[test]
fn words_that_came_behind_the_look_are_entered_as_they_stand() {
    let mut harness = sent();
    harness.advance(5_000);
    answer(&mut harness, 1, Some("absent"));
    assert_eq!(kinds(&harness), ["fill", "look", "fill"]);
    answer(&mut harness, 0, None);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r"]);
    // The box was empty again by the time it got to the second.
    answered(&mut harness, WORDS);
    answer(&mut harness, 2, None);
    assert_asked(&harness, &json!({ "text": " ", "over": WORDS }));
    harness.advance(60_000);
    assert_eq!(harness.typed(), ["\r"]);
}

/// What was asked for first came after all, unheard, and is no draft of the person's.
#[test]
fn words_that_came_unheard_are_known_for_ours() {
    let mut harness = sent();
    harness.advance(5_000);
    answer(&mut harness, 1, Some("absent"));
    harness.advance(4_000);
    answer(&mut harness, 2, Some("draft"));
    assert_eq!(kinds(&harness), ["fill", "look", "fill", "look"]);
    answer(&mut harness, 3, None);
    harness.advance(100);
    assert_eq!(harness.typed(), ["\r"]);
}

#[test]
fn words_that_never_stay_are_pasted() {
    let mut harness = sent();
    for look in [1, 3, 5] {
        harness.advance(5_000);
        assert!(harness.typed().is_empty());
        answer(&mut harness, look, Some("absent"));
    }
    assert_eq!(harness.typed(), [PASTED]);
    let asked = ["fill", "look", "fill", "look", "fill", "look", "once"];
    assert_eq!(kinds(&harness), asked);
    // What was asked for may come beside the paste yet.
    answer(&mut harness, 4, None);
    harness.advance(100);
    assert_eq!(harness.typed(), [PASTED], "not before the last answer");
    answer(&mut harness, 6, None);
    harness.advance(100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
}

#[test]
fn a_late_refusal_is_one_all_the_same() {
    for (refusal, detail) in [("draft", "draft"), ("dialog", "dialog")] {
        let mut harness = sent();
        harness.advance(6_000);
        answer(&mut harness, 0, Some(refusal));
        harness.advance(60_000);
        assert!(harness.typed().is_empty(), "{refusal}");
        assert_eq!(queue_texts(&harness), [(WORDS.to_owned(), true)]);
        assert_matches(
            harness.items().last().expect("a notice"),
            json!({ "body": { "code": "submit_blocked", "params": { "detail": detail } } }),
        );
    }
}

#[test]
fn a_late_word_that_the_plugin_cannot_fill_the_box_has_them_pasted_at_once() {
    for refusal in ["unknown", "no_composer"] {
        let mut harness = sent();
        harness.advance(6_000);
        answer(&mut harness, 0, Some(refusal));
        harness.advance(100);
        assert_eq!(harness.typed(), [PASTED, "\r"], "{refusal}");
    }
}

#[test]
fn a_plugin_that_never_answers_is_asked_for_25_seconds_and_once_more_after_the_paste() {
    let mut harness = sent();
    harness.advance(24_900);
    assert_eq!(kinds(&harness), ["fill", "look", "look", "look", "look"]);
    assert!(harness.typed().is_empty());
    harness.advance(100);
    assert_eq!(harness.typed(), [PASTED]);
    assert_eq!(kinds(&harness).last(), Some(&"once"));
    harness.advance(5_100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
}

/// The first answers come between the paste and its Enter: the words may stand there twice.
#[test]
fn an_answer_right_after_the_paste_has_the_words_stand_there_once_before_the_enter() {
    let mut harness = sent();
    harness.advance(25_000);
    for late in 0..5 {
        answer(&mut harness, late, None);
    }
    harness.advance(4_000);
    assert_eq!(harness.typed(), [PASTED], "not before the last answer");
    answer(&mut harness, 5, None);
    harness.advance(100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
    answered(&mut harness, WORDS);
    // It answers again: the next message goes in as ever.
    harness.send("k2", "And the logout").ok();
    assert_eq!(kinds(&harness).split_off(6), ["fill"]);
}

/// It got through what it was asked before the paste, and takes as long for the rest.
#[test]
fn a_plugin_that_catches_up_is_waited_for_once_more() {
    for is_heard in [true, false] {
        let mut harness = sent();
        harness.advance(29_000);
        answer(&mut harness, 0, None);
        harness.advance(24_900);
        assert_eq!(harness.typed(), [PASTED]);
        if is_heard {
            answer(&mut harness, 5, None);
        } else {
            harness.advance(100);
        }
        harness.advance(100);
        assert_eq!(harness.typed(), [PASTED, "\r"]);
    }
}

#[test]
fn a_dialog_that_came_up_meanwhile_is_not_given_the_enter() {
    let mut harness = sent();
    harness.advance(25_000);
    answer(&mut harness, 5, Some("dialog"));
    harness.advance(60_000);
    assert_eq!(enters(&harness), 0);
    assert_eq!(queue_texts(&harness), [(WORDS.to_owned(), true)]);
}

/// The plugin never answers, and the words were pasted and entered.
fn silent() -> Harness {
    let mut harness = sent();
    harness.advance(30_100);
    assert_eq!(harness.typed(), [PASTED, "\r"]);
    harness
}

#[test]
fn after_a_silent_plugin_each_message_waits_for_five_seconds_only() {
    let mut harness = silent();
    answered(&mut harness, WORDS);
    for (key, words) in [("k2", "Two"), ("k3", "Three")] {
        let before = asked(&harness).len();
        harness.send(key, words).ok();
        assert_eq!(kinds(&harness).split_off(before), ["empty"]);
        harness.advance(5_100);
        let typed = harness.typed();
        let paste = format!("\u{1b}[200~{words}\u{1b}[201~");
        assert_eq!(typed[typed.len() - 2..], [paste, "\r".to_owned()]);
        // Nothing was asked for that could come after all.
        assert_eq!(asked(&harness).len(), before + 1);
        answered(&mut harness, words);
    }
}

#[test]
fn once_it_answers_again_so_does_the_next_message_go_in_by_it() {
    let mut harness = silent();
    answered(&mut harness, WORDS);
    harness.send("k2", "Two").ok();
    let at = asked(&harness).len() - 1;
    answer(&mut harness, at, Some("absent"));
    assert_eq!(kinds(&harness).split_off(at), ["empty", "fill"]);
    answer(&mut harness, at + 1, None);
    harness.advance(100);
    assert_eq!(harness.typed(), [PASTED, "\r", "\r"]);
}

#[test]
fn a_new_plugin_in_the_same_program_is_asked_as_any() {
    let mut harness = silent();
    harness.lines(vec![
        user(WORDS),
        turn_start("t1"),
        hello(),
        turn_end("t1", "answer"),
    ]);
    harness.send("k2", "Two").ok();
    harness.advance(5_000);
    assert_eq!(harness.typed(), [PASTED, "\r"], "nothing is pasted yet");
}

/// What was asked for comes after the same words went in as a paste: they are taken out again, but
/// not while they may be the ones that wait for the Enter.
#[test]
fn words_that_come_after_their_enter_leave_the_box_once_the_cli_has_them() {
    for is_told_first in [true, false] {
        let mut harness = silent();
        if is_told_first {
            harness.line(user(WORDS));
        }
        answer(&mut harness, 0, None);
        assert_eq!(kinds(&harness).last() == Some(&"empty"), is_told_first);
        if !is_told_first {
            harness.line(user(WORDS));
        }
        assert_asked(&harness, &json!({ "text": " ", "over": WORDS }));
        let count = asked(&harness).len();
        harness.lines(vec![turn_start("t1"), turn_end("t1", "answer")]);
        harness.send("k2", "Two").ok();
        // Nobody heard what came of that.
        answer(&mut harness, count, Some("absent"));
        assert_eq!(kinds(&harness).split_off(count), ["empty", "fill"]);
    }
}

/// What it was asked since passed what it was at.
#[test]
fn words_that_come_once_the_box_was_emptied_do_not_keep_the_next_message_out() {
    let mut harness = silent();
    answered(&mut harness, WORDS);
    harness.send("k2", "Two").ok();
    let at = asked(&harness).len() - 1;
    answer(&mut harness, at, Some("absent"));
    answer(&mut harness, 0, None);
    for (next, refusal) in [ELSE, ELSE, THERE, THERE].into_iter().enumerate() {
        answer(&mut harness, at + 1 + next, refusal);
    }
    let asked = ["empty", "fill", "empty", "empty", "fill"];
    assert_eq!(kinds(&harness).split_off(at), asked);
    harness.advance(100);
    assert_eq!(enters(&harness), 2);
    answered(&mut harness, "Two");
    // Minutes later nothing of it comes any more.
    for (key, words, asked) in [("k3", "Three", 2), ("k4", "Four", 1)] {
        harness.advance(120_000);
        let at = kinds(&harness).len();
        harness.send(key, words).ok();
        for left in (0..asked).rev() {
            let next = kinds(&harness).len() - 1;
            answer(&mut harness, next, if left == 0 { THERE } else { GONE });
        }
        assert_eq!(kinds(&harness).len(), at + asked);
        harness.advance(100);
        assert_eq!(fills(&harness).last().expect("a fill"), words);
        answered(&mut harness, words);
    }
    assert_eq!(enters(&harness), 4);
}

/// The person may have pasted it: only a box with words of ours in it is emptied.
#[test]
fn a_picture_alone_in_the_box_keeps_the_next_message_out() {
    let mut harness = silent();
    answered(&mut harness, WORDS);
    harness.send("k2", "Two").ok();
    assert_asked(&harness, &json!({ "text": " ", "over": "Two" }));
}

/// Pasted behind a draft nobody could tell of, short words are no line of their own in what went.
#[test]
fn words_that_went_along_with_a_draft_leave_the_box_too() {
    let mut harness = Harness::started();
    harness.send("k1", "go on").ok();
    harness.advance(30_100);
    answered(&mut harness, "a draft of mine go on");
    answer(&mut harness, 0, None);
    assert_asked(&harness, &json!({ "text": " ", "over": "go on" }));
}

/// The late answer is lost too: the next message finds the words there, and not the person's.
#[test]
fn words_left_there_do_not_keep_the_next_message_out() {
    let mut harness = silent();
    answered(&mut harness, WORDS);
    harness.send("k2", "Two").ok();
    let at = asked(&harness).len() - 1;
    answer(&mut harness, at, Some("draft"));
    assert_asked(&harness, &json!({ "text": " ", "over": WORDS }));
    answer(&mut harness, at + 1, None);
    assert_eq!(asked(&harness).last().expect("one")["text"], "Two ");
    answer(&mut harness, at + 2, None);
    harness.advance(100);
    assert_eq!(enters(&harness), 2);
    assert!(harness.viewer().queue.is_empty());
}

#[test]
fn the_persons_own_draft_is_never_emptied_for_words_that_may_have_come_late() {
    let mut harness = silent();
    answered(&mut harness, WORDS);
    harness.send("k2", "Two").ok();
    let at = asked(&harness).len() - 1;
    answer(&mut harness, at, Some("draft"));
    answer(&mut harness, at + 1, Some("draft"));
    harness.advance(60_000);
    assert_eq!(queue_texts(&harness), [("Two".to_owned(), true)]);
    assert_eq!(enters(&harness), 1);
}

#[test]
fn a_dialog_seen_while_it_was_asked_again_leaves_no_words_behind() {
    let mut harness = sent();
    harness.advance(5_000);
    // The words went in, unheard, and then a dialog came up.
    answer(&mut harness, 1, Some("dialog"));
    assert_eq!(queue_texts(&harness), [(WORDS.to_owned(), true)]);
    // It closed, and the message goes again.
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    answer(&mut harness, 2, Some("draft"));
    answer(&mut harness, 3, None);
    answer(&mut harness, 4, None);
    harness.advance(100);
    assert_eq!(kinds(&harness).split_off(2), ["empty", "empty", "fill"]);
    assert_eq!(harness.typed(), ["\r"]);
}

#[test]
fn a_message_stopped_while_the_plugin_is_slow_leaves_the_box_empty_for_the_next() {
    for is_heard in [true, false] {
        let mut harness = sent();
        harness.advance(6_000);
        harness.command("s1", json!({ "kind": "stop" })).ok();
        assert_eq!(queue_texts(&harness), [(WORDS.to_owned(), true)]);
        if is_heard {
            answer(&mut harness, 0, None);
            assert_asked(&harness, &json!({ "text": " ", "over": WORDS }));
        }
        let at = asked(&harness).len();
        harness.command("r1", json!({ "kind": "retry" })).ok();
        assert_eq!(kinds(&harness).split_off(at), ["empty"]);
        answer(&mut harness, at, Some("absent"));
        assert_eq!(kinds(&harness).split_off(at), ["empty", "fill"]);
        assert!(harness.typed().is_empty());
    }
}

#[test]
fn a_box_to_be_emptied_first_is_waited_for_as_long() {
    for is_heard in [true, false] {
        let mut harness = sent();
        harness.command("s1", json!({ "kind": "stop" })).ok();
        harness.command("r1", json!({ "kind": "retry" })).ok();
        harness.advance(24_900);
        assert_eq!(kinds(&harness).split_off(1), ["empty"; 5]);
        assert!(harness.typed().is_empty());
        if is_heard {
            answer(&mut harness, 3, Some("absent"));
            assert_eq!(kinds(&harness).last(), Some(&"fill"));
            continue;
        }
        harness.advance(200);
        assert_eq!(harness.typed(), [PASTED, "\r"]);
        // Nothing was asked for that could come after all.
        assert_eq!(asked(&harness).len(), 6);
    }
}

#[test]
fn a_message_with_a_picture_is_asked_after_behind_its_picture() {
    let mut harness = Harness::started();
    harness
        .command_from(
            ViewerKind::Desktop,
            "k1",
            json!({ "kind": "send", "text": WORDS, "images": ["p"] }),
            vec![image("p")],
        )
        .ok();
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    harness.advance(5_000);
    assert_asked(&harness, &json!({ "mode": "append", "over": WORDS }));
    answer(&mut harness, 2, None);
    harness.advance(100);
    assert_eq!(enters(&harness), 1);
    assert_eq!(harness.typed().len(), 2, "the picture's path and the Enter");
}

#[test]
fn a_command_is_waited_for_too_and_never_pasted_into_a_dialog() {
    let mut harness = Harness::started();
    harness.send("k1", "/compact").ok();
    harness.advance(20_000);
    assert!(harness.typed().is_empty());
    harness.line(event(
        json!({ "kind": "attention", "reason": "permission", "message": "", "skipped": false }),
    ));
    harness.advance(60_000);
    assert!(harness.typed().is_empty());
    assert_eq!(queue_texts(&harness), [("/compact".to_owned(), true)]);
}

#[test]
fn words_for_the_next_step_go_in_once_during_a_turn() {
    for person in [PersonMessages::NextStep, PersonMessages::AtOnce] {
        let mut harness = working(person);
        harness.next_step("news", WORDS).ok();
        harness.advance(6_000);
        answer(&mut harness, 0, None);
        harness.advance(100);
        assert_eq!(harness.typed(), ["\r"], "{person:?}");
        answer(&mut harness, 1, Some("absent"));
        harness.next_step("more", "And the docs").ok();
        assert_eq!(asked(&harness)[2]["text"], "And the docs ", "{person:?}");
    }
}

/// After a stopped turn the CLI gives its words back to the box: a slow plugin says so yet.
#[test]
fn words_given_back_are_looked_for_as_patiently() {
    let mut harness = working(PersonMessages::AtOnce);
    harness.send("k1", WORDS).ok();
    answer(&mut harness, 0, None);
    harness.advance(100);
    harness.line(user(WORDS));
    harness.advance(6_000);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(1_500);
    assert_eq!(kinds(&harness), ["fill", "look"]);
    harness.advance(15_000);
    assert_eq!(kinds(&harness), ["fill", "look", "look", "look", "look"]);
    assert_eq!(enters(&harness), 1);
    answer(&mut harness, 1, None);
    harness.advance(100);
    assert_eq!(enters(&harness), 2);
    assert_eq!(harness.typed(), ["\r", "\r"]);
}

#[test]
fn words_nobody_found_in_time_are_not_typed_behind_themselves() {
    let mut harness = working(PersonMessages::AtOnce);
    harness.send("k1", WORDS).ok();
    answer(&mut harness, 0, None);
    harness.advance(100);
    harness.line(user(WORDS));
    harness.advance(6_000);
    harness.line(turn_end("t1", "aborted"));
    harness.advance(1_500 + 25_000 + 20_000);
    let at = asked(&harness).len() - 1;
    assert_eq!(kinds(&harness)[at], "empty");
    // They were there all along.
    answer(&mut harness, at, Some("draft"));
    assert_eq!(asked(&harness)[at + 1]["over"], WORDS);
    answer(&mut harness, at + 1, None);
    answer(&mut harness, at + 2, None);
    harness.advance(100);
    assert_eq!(kinds(&harness).split_off(at), ["empty", "empty", "fill"]);
    assert_eq!(enters(&harness), 2);
}

#[test]
fn a_card_shown_while_it_was_waited_for_changes_nothing_of_the_words() {
    let mut harness = working(PersonMessages::NextStep);
    harness.next_step("news", WORDS).ok();
    harness.advance(4_000);
    harness.line(permission("7"));
    harness.advance(2_000);
    answer(&mut harness, 0, Some("dialog"));
    harness.advance(100);
    assert!(harness.typed().is_empty());
    assert_eq!(queue_texts(&harness), [(WORDS.to_owned(), true)]);
}
