//! A message that is over and stands in the terminal's box all the same: its Enter did nothing, or
//! the CLI gave it back. It is no draft of the person's, and keeps none of the next ones out.

mod support;

use cm_chat::conversation::{Fact, Observation, PersonMessages};
use cm_chat_proto::{ItemBody, PermissionModeId, ViewerKind, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{
    ELSE, GONE, THERE, TerminalBox, answer, answered, asked, enters, filled, fills,
    free_for_picture, idle, kinds, looked, not_started, queue_texts, sent_with_picture, untaken,
};
use support::{Harness, event, hello, image, turn_end, turn_start, user};

const EVERY: [PersonMessages; 3] = [
    PersonMessages::AfterTurn,
    PersonMessages::NextStep,
    PersonMessages::AtOnce,
];

/// How often a message was kept out by what the box holds.
fn kept_out(harness: &Harness) -> usize {
    let is_told = |body: &ItemBody| matches!(body, ItemBody::Notice { code, .. } if code == notice::SUBMIT_BLOCKED);
    let items = harness.items();
    items.iter().filter(|item| is_told(&item.body)).count()
}

fn stop(harness: &mut Harness) {
    harness.command("s1", json!({ "kind": "stop" })).ok();
}

fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read", "text": words }))
}

/// `there` stands in the box whatever is done, and the plugin says so for `ms`.
fn stands_there(harness: &mut Harness, there: &str, ms: i64) {
    let mut at = asked(harness).len();
    for _ in 0..ms / 100 {
        harness.advance(100);
        while let Some(question) = asked(harness).get(at) {
            let refusal = if question["over"] == there {
                THERE
            } else {
                ELSE
            };
            answer(harness, at, refusal);
            at += 1;
        }
    }
}

/// The CLI had time to see the last Enter. `next` is sent, and goes in once `left` made way for it.
fn goes_in_past(harness: &mut Harness, left: &str, next: &str) {
    harness.advance(2_000);
    let (at, count) = (kinds(harness).len(), enters(harness));
    harness.send("next", next).ok();
    makes_way(harness, left, at);
    assert_eq!(enters(harness), count + 1);
    assert_eq!(fills(harness).last().expect("a fill"), next);
    assert!(queue_texts(harness).iter().all(|(_, is_failed)| !is_failed));
    assert_eq!(kept_out(harness), 0);
}

/// The next message, asked for as the plugin's `at`th, finds `left` in the box.
fn makes_way(harness: &mut Harness, left: &str, at: usize) {
    filled(harness, ELSE);
    let question = asked(harness).pop().expect("a question");
    assert_eq!(
        (&question["text"], &question["over"]),
        (&json!(" "), &json!(left))
    );
    filled(harness, THERE);
    filled(harness, THERE);
    assert_eq!(kinds(harness).split_off(at), ["fill", "empty", "fill"]);
}

/// The terminal shows the CLI's transcript, and the person stops what does not move.
#[test]
fn a_message_stopped_before_anything_came_of_it_makes_way() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    harness.advance(3_000);
    stop(&mut harness);
    harness.advance(17_000);
    assert_eq!(not_started(&harness), 1);
    goes_in_past(&mut harness, "one", "two");
    assert_eq!(not_started(&harness), 1, "said once");
}

/// Sent again word for word, it goes in once.
#[test]
fn the_same_words_sent_again_make_way_for_themselves() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    stop(&mut harness);
    harness.advance(20_000);
    goes_in_past(&mut harness, "one", "one");
}

#[test]
fn a_message_that_nothing_moved_makes_way_once_the_person_was_told() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    // The last of the Enters has its time too.
    stands_there(&mut harness, "one", 30_000);
    assert_eq!(not_started(&harness), 1);
    goes_in_past(&mut harness, "one", "two");
    assert_eq!(not_started(&harness), 1, "said once");
}

/// The box holds what the person made of it since, or something else.
#[test]
fn a_draft_of_the_persons_still_keeps_the_next_out() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    harness.advance(20_000);
    let at = kinds(&harness).len();
    harness.send("k2", "two").ok();
    filled(&mut harness, ELSE);
    filled(&mut harness, ELSE);
    assert_eq!(kinds(&harness).split_off(at), ["fill", "empty"]);
    assert_eq!(queue_texts(&harness), [("two".to_owned(), true)]);
    assert_eq!((kept_out(&harness), enters(&harness)), (1, 1));
    // It was looked for once and for all.
    harness.command("r1", json!({ "kind": "retry" })).ok();
    filled(&mut harness, ELSE);
    assert_eq!(kinds(&harness).last(), Some(&"fill"));
    assert_eq!(kept_out(&harness), 2);
}

/// Words the notice does not show whole, or a picture, are nowhere but in the box.
#[test]
fn nothing_is_taken_out_that_nobody_could_read_elsewhere() {
    let mut long = idle(PersonMessages::AfterTurn);
    long.send("k1", &"so many words ".repeat(200)).ok();
    filled(&mut long, THERE);
    for mut harness in [long, sent_with_picture(PersonMessages::AfterTurn)] {
        harness.advance(20_000);
        assert_eq!(not_started(&harness), 1);
        let at = kinds(&harness).len();
        harness.send("k2", "two").ok();
        filled(&mut harness, ELSE);
        assert_eq!(kinds(&harness).split_off(at), ["fill"]);
        assert_eq!(kept_out(&harness), 1);
    }
}

/// The same where the daemon types them again by itself, which was in vain each time.
#[test]
fn nor_is_it_when_the_words_went_in_again_by_themselves() {
    let long = "so many words ".repeat(200);
    for (words, is_kept) in [("one", false), (&*long, true)] {
        let mut harness = idle(PersonMessages::AtOnce);
        harness.send("k1", words).ok();
        for _ in 0..3 {
            filled(&mut harness, THERE);
            looked(&mut harness, 5_000, ELSE);
            harness.advance(15_000);
            if enters(&harness) < 3 {
                filled(&mut harness, GONE);
            }
        }
        assert_eq!(not_started(&harness), 1);
        let mut terminal = TerminalBox::holding(&harness, words.trim());
        harness.next_step("d1", "two").ok();
        terminal.pass(&mut harness, 20_000);
        assert_eq!(terminal.sent.is_empty(), is_kept, "{words:.10}");
        assert_eq!(kept_out(&harness), usize::from(is_kept), "{words:.10}");
    }
}

/// A hook of the person's refuses the prompt: the CLI says that it took it, puts it back into its
/// box, and says no more.
#[test]
fn the_person_is_told_of_a_message_that_was_refused_and_the_next_goes_in() {
    for person in EVERY {
        let mut harness = idle(person);
        harness.send("k1", "one").ok();
        filled(&mut harness, THERE);
        harness.line(user("one"));
        looked(&mut harness, 20_000, THERE);
        assert_eq!(kinds(&harness), ["fill", "look"], "{person:?}");
        assert_eq!(not_started(&harness), 1, "{person:?}");
        goes_in_past(&mut harness, "one", "two");
        answered(&mut harness, "two");
        harness.advance(600_000);
        assert_eq!(not_started(&harness), 1, "said once, {person:?}");
    }
}

/// No turn is waited for any more: what vanishes after it has its usual time.
#[test]
fn a_refused_message_is_no_turn_to_come_for_those_behind_it() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.line(user("one"));
    harness.advance(20_000);
    let at = kinds(&harness).len();
    harness.next_step("d2", "two").ok();
    makes_way(&mut harness, "one", at);
    looked(&mut harness, 5_000, GONE);
    harness.advance(14_999);
    assert_eq!(fills(&harness), ["one", "two", "two"]);
    harness.advance(1);
    assert_eq!(fills(&harness), ["one", "two", "two", "two"]);
}

/// A hook was at the prompt before it for so long that the person heard nothing came of it.
#[test]
fn a_message_refused_once_the_person_was_told_makes_way() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    looked(&mut harness, 5_000, GONE);
    harness.advance(15_000);
    assert_eq!(not_started(&harness), 1);
    harness.line(user("one"));
    harness.advance(20_000);
    goes_in_past(&mut harness, "one", "two");
    assert_eq!(not_started(&harness), 1, "said once");
}

/// The hooks the person has the CLI run as it starts are at work, so it says nothing, and somebody
/// at the terminal took the message back into the box with Esc.
#[test]
fn a_message_given_back_before_the_cli_said_anything_makes_way_for_itself_and_the_next() {
    for person in [PersonMessages::NextStep, PersonMessages::AtOnce] {
        let mut harness = idle(person);
        harness.next_step("d1", "one").ok();
        filled(&mut harness, THERE);
        looked(&mut harness, 5_000, GONE);
        let mut terminal = TerminalBox::holding(&harness, "one");
        harness.next_step("d2", "two").ok();
        terminal.pass(&mut harness, 700_000);
        let sent = terminal.sent.join("\n");
        assert!(
            sent.contains("one") && sent.contains("two"),
            "{person:?} {sent:?}"
        );
    }
}

/// The turn it was handed to is over: what the CLI tells of it is of the next.
#[test]
fn what_a_turn_did_not_read_and_a_hook_refuses_makes_way() {
    for person in [PersonMessages::NextStep, PersonMessages::AtOnce] {
        let mut harness = idle(person);
        harness.line(turn_start("t1"));
        harness.send("k1", "one").ok();
        filled(&mut harness, THERE);
        harness.lines(vec![turn_end("t1", "answer"), user("one")]);
        stands_there(&mut harness, "one", 30_000);
        goes_in_past(&mut harness, "one", "two");
        assert_eq!(not_started(&harness), 1, "{person:?}");
    }
}

/// The plugin does not look while a dialog has the keys.
#[test]
fn a_message_looked_for_under_a_dialog_is_looked_for_again() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    answered(&mut harness, "one");
    harness.advance(2_000);
    harness.send("k2", "two").ok();
    filled(&mut harness, ELSE);
    filled(&mut harness, Some("dialog"));
    assert_eq!(queue_texts(&harness), [("two".to_owned(), true)]);
    let at = kinds(&harness).len();
    harness.screen(Observation::Mode(None));
    harness.screen(Observation::Mode(Some(PermissionModeId::Default)));
    makes_way(&mut harness, "one", at);
    assert_eq!((enters(&harness), kept_out(&harness)), (2, 1));
}

/// The hook is at it still, or the CLI has it: the box is empty.
#[test]
fn nothing_is_said_of_a_message_whose_hook_takes_its_time() {
    for person in EVERY {
        let mut harness = idle(person);
        harness.send("k1", "one").ok();
        filled(&mut harness, THERE);
        harness.line(user("one"));
        looked(&mut harness, 20_000, GONE);
        harness.advance(60_000);
        harness.lines(vec![
            read("one"),
            turn_start("t1"),
            turn_end("t1", "answer"),
        ]);
        assert_eq!(kinds(&harness), ["fill", "look"], "{person:?}");
        assert_eq!(
            (not_started(&harness), enters(&harness)),
            (0, 1),
            "{person:?}"
        );
    }
}

/// The next is on its way in before anybody looked: the person hears of the first all the same.
#[test]
fn a_refused_message_is_told_of_as_it_makes_way() {
    let mut harness = idle(PersonMessages::NextStep);
    harness.line(turn_start("t1"));
    harness.next_step("d1", "one").ok();
    filled(&mut harness, THERE);
    harness.line(user("one"));
    assert_eq!(not_started(&harness), 0);
    goes_in_past(&mut harness, "one", "two");
    assert_eq!(not_started(&harness), 1);
}

/// What a turn was handed is followed until it is read: it goes in again after that turn.
#[test]
fn a_message_given_back_during_a_turn_is_not_given_up() {
    for person in [PersonMessages::NextStep, PersonMessages::AtOnce] {
        let mut harness = idle(person);
        harness.line(turn_start("t1"));
        harness.send("k1", "one").ok();
        filled(&mut harness, THERE);
        harness.line(user("one"));
        harness.advance(2_000);
        harness.next_step("d1", "two").ok();
        makes_way(&mut harness, "one", 1);
        harness.lines(vec![user("two"), read("two")]);
        assert_eq!(not_started(&harness), 0, "{person:?}");
        assert_eq!(untaken(&harness), ["k1"], "{person:?}");
        harness.line(turn_end("t1", "answer"));
        looked(&mut harness, 1_500, GONE);
        harness.advance(20_000);
        assert_eq!(fills(&harness), ["one", "two", "two", "one"], "{person:?}");
    }
}

/// Stopped before it said anything, a turn gives its prompt back too. The person knows.
#[test]
fn a_message_whose_turn_was_stopped_at_once_makes_way_without_a_word() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    harness.lines(vec![user("one"), read("one"), turn_start("t1")]);
    stop(&mut harness);
    harness.line(turn_end("t1", "aborted"));
    goes_in_past(&mut harness, "one", "two");
    assert_eq!(not_started(&harness), 0);
}

#[test]
fn a_command_whose_enter_did_nothing_makes_way_and_the_person_is_told() {
    for person in EVERY {
        let mut harness = idle(person);
        harness.send("k1", "/compact keep the plan").ok();
        filled(&mut harness, THERE);
        goes_in_past(&mut harness, "/compact keep the plan", "two");
        assert_eq!(not_started(&harness), 1, "{person:?}");
    }
}

/// Somebody at the terminal has the CLI show it once more, and leaves it there.
#[test]
fn nothing_is_said_of_a_command_that_ran() {
    let ran = [
        event(json!({ "kind": "command_output", "name": "status", "args": "", "text": "Well." })),
        event(json!({ "kind": "compact", "isOn": true })),
        turn_start("t1"),
    ];
    let over = [
        None,
        Some(event(json!({ "kind": "compact", "isOn": false }))),
        Some(turn_end("t1", "answer")),
    ];
    for (ran, over) in ran.into_iter().zip(over) {
        let mut harness = idle(PersonMessages::AfterTurn);
        harness.send("k1", "/status").ok();
        filled(&mut harness, THERE);
        harness.line(ran);
        harness.lines(over.into_iter().collect());
        goes_in_past(&mut harness, "/status", "two");
        assert_eq!(not_started(&harness), 0);
    }
}

/// It went in as a paste, which a box may show as one: known for it only until the CLI has it.
#[test]
fn a_paste_of_the_persons_is_not_taken_for_a_message_the_cli_had_late() {
    for is_told in [false, true] {
        let mut harness = idle(PersonMessages::AfterTurn);
        harness.send("k1", "one").ok();
        harness.advance(30_100 + 20_000);
        assert_eq!((enters(&harness), not_started(&harness)), (1, 1));
        if is_told {
            harness.lines(vec![
                user("one"),
                turn_start("t1"),
                turn_end("t1", "answer"),
            ]);
        }
        // All that was asked of the plugin: nothing comes late any more.
        for at in 0..asked(&harness).len() {
            answer(&mut harness, at, GONE);
        }
        harness.send("k2", "two").ok();
        let at = asked(&harness).len() - 1;
        for _ in 0..3 {
            filled(&mut harness, ELSE);
        }
        assert_eq!(kept_out(&harness), 1);
        let looks = asked(&harness).split_off(at);
        let is_as_a_paste = |look: &Value| look["over"] == "one" && look["isPasted"] == true;
        assert_eq!(looks.iter().any(is_as_a_paste), !is_told, "{looks:?}");
    }
}

/// Another `claude` starts, with an empty box: what stands there by then is the person's.
#[test]
fn what_the_claude_before_may_have_given_back_is_forgotten() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    answered(&mut harness, "one");
    let mode = json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true });
    harness.command("m1", mode).ok();
    harness.fact(Fact::ProgramExited { is_failure: false });
    harness.line(hello());
    let at = kinds(&harness).len();
    harness.send("k2", "two").ok();
    filled(&mut harness, ELSE);
    assert_eq!(kinds(&harness).split_off(at), ["fill"]);
    assert_eq!((kept_out(&harness), enters(&harness)), (1, 1));
}

/// Its picture was in the box as the person began to write there.
#[test]
fn a_picture_kept_out_while_the_last_message_is_looked_for_is_still_known_as_ours() {
    let mut harness = idle(PersonMessages::AfterTurn);
    harness.send("k1", "one").ok();
    filled(&mut harness, THERE);
    answered(&mut harness, "one");
    harness.advance(2_000);
    let look = json!({ "kind": "send", "text": "look", "images": ["p"] });
    harness
        .command_from(ViewerKind::Desktop, "k2", look, vec![image("p")])
        .ok();
    free_for_picture(&mut harness);
    harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
    harness.screen(Observation::ImageMarkers(1));
    filled(&mut harness, ELSE);
    assert_eq!(asked(&harness).pop().expect("a look")["over"], "one");
    filled(&mut harness, ELSE);
    assert_eq!((kept_out(&harness), enters(&harness)), (1, 1));
    harness.command("r1", json!({ "kind": "retry" })).ok();
    let look = asked(&harness).pop().expect("a look");
    assert_eq!((&look["text"], &look["over"]), (&json!(" "), &json!(" ")));
}
