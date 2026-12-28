//! What was entered, until Claude Code's record holds it: the person's own hooks run first, for
//! seconds maybe, and nothing else has the words should `claude` end meanwhile.

mod support;

use cm_chat::conversation::{Config, Fact, Observation, PersonMessages, SendState};
use cm_chat_proto::{ChatItem, ItemBody, ViewerKind, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::typing::{
    ELSE, GONE, THERE, entered, enters, filled, fills, free_for_picture, looked, queue_texts,
    queued, sent_with_picture,
};
use support::{Harness, at, config, event, hello, image, ready, text, turn_end, turn_start, user};

/// Claude Code's record takes a prompt.
fn recorded(text: &str) -> Value {
    event(json!({ "kind": "user_read", "text": text }))
}

fn unsent(text: &str) -> (String, bool) {
    (text.to_owned(), true)
}

/// `one` was entered, and `two` waits for its turn's end.
fn entered_with_one_behind() -> Harness {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.send("k2", "two").ok();
    harness
}

fn says_it_started_no_turn(harness: &Harness) -> bool {
    harness.items().iter().any(
        |item| matches!(&item.body, ItemBody::Notice { code, .. } if code == notice::TURN_NOT_STARTED),
    )
}

#[test]
fn comes_back_unsent_when_claude_ends_before_its_turn() {
    let ends = [
        Fact::ProgramExited { is_failure: true },
        Fact::BridgeExited,
        Fact::AccountStopping,
    ];
    for end in ends {
        for is_told in [false, true] {
            let mut harness = entered_with_one_behind();
            if is_told {
                harness.line(user("one"));
            }
            harness.fact(end.clone());
            assert!(harness.conversation.is_ended());
            assert_eq!(
                queue_texts(&harness),
                [unsent("one"), queued("two")],
                "{end:?}, told: {is_told}"
            );
        }
    }
}

#[test]
fn does_not_come_back_once_the_record_holds_it() {
    for held in [recorded("one"), turn_start("t1")] {
        let mut harness = entered_with_one_behind();
        harness.lines(vec![user("one"), held.clone()]);
        harness.fact(Fact::BridgeExited);
        assert_eq!(queue_texts(&harness), [queued("two")], "{held}");
    }
}

#[test]
fn taken_up_again_it_goes_only_once_the_person_sends_it() {
    let mut harness = entered_with_one_behind();
    harness.line(user("one"));
    // As the daemon keeps it all along: it may not hear that `claude` ended.
    let waiting = harness.conversation.waiting();
    let mut resumed = Harness::new();
    let now = at(resumed.now);
    let effects = resumed.conversation.restore(now, waiting, None, false);
    resumed.events.extend(effects.events);
    resumed.lines(vec![ready(), hello()]);
    resumed.advance(60_000);
    assert!(entered(&resumed).is_empty(), "nothing goes by itself");
    assert_eq!(queue_texts(&resumed), [unsent("one"), queued("two")]);
    // Nor for a command: the record may hold it after all, and it would go twice.
    resumed.send("c1", "/compact").ok();
    filled(&mut resumed, None);
    resumed.advance(60_000);
    assert_eq!(entered(&resumed), ["/compact"]);
    assert_eq!(queue_texts(&resumed), [unsent("one"), queued("two")]);
    resumed.command("r1", json!({ "kind": "retry" })).ok();
    assert_eq!(entered(&resumed), ["/compact", "one\n\ntwo"]);
}

#[test]
fn what_went_in_by_one_enter_comes_back_in_its_order() {
    let mut harness = Harness::started();
    harness.line(turn_start("t1"));
    harness.send("k1", "one").ok();
    harness.send("k2", "two").ok();
    harness.line(turn_end("t1", "answer"));
    filled(&mut harness, None);
    harness.line(user("one\n\ntwo"));
    harness.fact(Fact::BridgeExited);
    assert_eq!(queue_texts(&harness), [unsent("one"), queued("two")]);
}

#[test]
fn a_picture_is_held_until_the_record_holds_its_message() {
    for is_recorded in [false, true] {
        let mut harness = Harness::started();
        let send = json!({ "kind": "send", "text": "", "images": ["p"] });
        harness
            .command_from(ViewerKind::Desktop, "k1", send, vec![image("p")])
            .ok();
        free_for_picture(&mut harness);
        harness.line(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" }));
        harness.screen(Observation::ImageMarkers(1));
        harness.advance(100);
        assert_eq!(enters(&harness), 1);
        harness.line(event(
            json!({ "kind": "user", "text": "[Image #1]", "origin": "composer", "images": 1 }),
        ));
        if is_recorded {
            harness.line(recorded("[Image #1]"));
        }
        let is_held = harness.conversation.images_held().contains("p");
        assert_eq!(is_held, !is_recorded);
        harness.fact(Fact::BridgeExited);
        let queue = harness.viewer().queue;
        assert_eq!(queue.len(), usize::from(!is_recorded));
        assert!(queue.iter().all(|entry| entry.images == [image("p")]));
    }
}

/// The CLI queues what is entered as a background task's turn runs, for as long as that takes.
#[test]
fn behind_another_turn_it_is_held_until_it_is_read() {
    let read = [
        vec![],
        vec![recorded("one")],
        vec![turn_end("task", "answer"), turn_start("t1")],
    ];
    for lines in read {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.line(turn_start("task"));
        assert_eq!(harness.conversation.waiting().len(), 1, "not its own");
        harness.line(user("one"));
        harness.advance(90_000);
        assert!(!says_it_started_no_turn(&harness));
        harness.lines(lines.clone());
        let is_unread = lines.is_empty();
        assert_eq!(
            harness.conversation.waiting().len(),
            usize::from(is_unread),
            "{lines:?}"
        );
        harness.fact(Fact::BridgeExited);
        assert_eq!(harness.viewer().queue.len(), usize::from(is_unread));
    }
}

/// The person's own hooks may take longer than that, or turn it away, which nobody says: nothing
/// else holds the words.
#[test]
fn comes_back_also_when_nothing_came_of_it_in_20_s() {
    for is_told in [false, true] {
        let mut harness = entered_with_one_behind();
        harness
            .command("x", json!({ "kind": "unqueue", "entry": "k2" }))
            .ok();
        if is_told {
            harness.line(user("one"));
        }
        harness.advance(90_000);
        assert_eq!(says_it_started_no_turn(&harness), !is_told);
        assert!(queue_texts(&harness).is_empty(), "it may still begin");
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert_eq!(queue_texts(&harness), [unsent("one")], "told: {is_told}");
    }
}

#[test]
fn a_late_one_is_let_go_with_the_next_turn() {
    let next = [
        vec![user("one"), recorded("one"), turn_start("t1")],
        vec![user("one"), turn_start("t1")],
        vec![turn_start("task")],
    ];
    for lines in next {
        let mut harness = Harness::started();
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.advance(20_500);
        assert!(says_it_started_no_turn(&harness));
        harness.lines(lines.clone());
        harness.fact(Fact::BridgeExited);
        assert!(queue_texts(&harness).is_empty(), "{lines:?}");
    }
}

#[test]
fn the_words_of_a_late_one_sent_again_are_the_newer_ones() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.advance(20_500);
    let said = harness.items();
    harness.send("k2", "one").ok();
    filled(&mut harness, None);
    harness.lines(vec![user("one"), turn_start("t1")]);
    harness.line(turn_end("t1", "answer"));
    harness.advance(60_000);
    let is_late = |item: &&ChatItem| matches!(&item.body, ItemBody::Notice { code, .. } if code == notice::TURN_NOT_STARTED);
    let items = harness.items();
    assert_eq!(items.iter().filter(is_late).count(), said.len());
    harness.fact(Fact::BridgeExited);
    assert!(queue_texts(&harness).is_empty());
}

/// A window whose connection dropped before the answer asks what became of its message.
fn state_of(harness: &mut Harness, key: &str) -> SendState {
    let now = at(harness.now);
    harness.conversation.send_state(now, key)
}

#[test]
fn a_late_one_goes_when_its_send_is_repeated() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.advance(19_000);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
    harness.advance(1_500);
    assert_eq!(state_of(&mut harness, "k1"), SendState::Unstarted);
    for goes in [true, false] {
        let before = entered(&harness).len();
        assert!(harness.send("k1", "one").is_ok());
        assert_eq!(entered(&harness).len(), before + usize::from(goes));
        assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
        if goes {
            filled(&mut harness, None);
            harness.lines(vec![user("one"), turn_start("t1")]);
        }
    }
}

#[test]
fn a_late_one_the_cli_takes_after_all_does_not_go_twice() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.advance(20_500);
    harness.line(user("one"));
    assert_eq!(state_of(&mut harness, "k1"), SendState::Taken);
    assert!(harness.send("k1", "one").is_ok());
    assert_eq!(fills(&harness), ["one"]);
}

/// Its whole turn may be among the events that were lost.
#[test]
fn what_may_have_had_its_turn_does_not_come_back_that_late() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.line(event(json!({ "kind": "gap", "lost": 3 })));
    harness.advance(20_500);
    assert!(!says_it_started_no_turn(&harness));
    harness.fact(Fact::BridgeExited);
    assert!(queue_texts(&harness).is_empty());
}

#[test]
fn is_known_by_its_place_when_a_plugin_changed_its_words() {
    let mut harness = Harness::started();
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.lines(vec![user("ONE, please"), turn_start("t1")]);
    harness.advance(60_000);
    assert!(!says_it_started_no_turn(&harness));
    harness.fact(Fact::BridgeExited);
    assert!(queue_texts(&harness).is_empty());
}

#[test]
fn what_was_entered_after_clear_comes_back_too() {
    let mut harness = Harness::started();
    harness.line(event(
        json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }),
    ));
    harness.send("k1", "one").ok();
    filled(&mut harness, None);
    harness.line(user("one"));
    harness.fact(Fact::BridgeExited);
    assert_eq!(queue_texts(&harness), [unsent("one")]);
}

#[test]
fn words_that_leave_claude_code_do_not_come_back() {
    for words in ["exit", ":q"] {
        let mut harness = Harness::started();
        harness.send("k1", words).ok();
        filled(&mut harness, None);
        harness.fact(Fact::ProgramExited { is_failure: false });
        assert!(queue_texts(&harness).is_empty(), "{words}");
    }
}

#[test]
fn what_the_daemon_sent_is_the_daemons_to_follow() {
    let mut harness = Harness::started();
    harness.next_step("d1", "report").ok();
    filled(&mut harness, None);
    harness.fact(Fact::BridgeExited);
    assert!(queue_texts(&harness).is_empty());
}

/// A task's or a goal's conversation, which goes on by itself.
fn crews(person: PersonMessages) -> Harness {
    Harness::with(Config { person, ..config() })
}

/// `harness`'s conversation once its `claude` runs again.
fn resumed(harness: &Harness, person: PersonMessages) -> Harness {
    let waiting = harness.conversation.waiting();
    let mut resumed = crews(person);
    let now = at(resumed.now);
    let effects = resumed.conversation.restore(now, waiting, None, false);
    resumed.events.extend(effects.events);
    resumed.lines(vec![ready(), hello()]);
    resumed
}

const CREWS: [PersonMessages; 2] = [PersonMessages::NextStep, PersonMessages::AtOnce];

/// Nobody may be there to send them again.
#[test]
fn in_a_crews_conversation_the_persons_words_go_in_again_by_themselves() {
    for (person, is_told) in CREWS.into_iter().flat_map(|it| [(it, false), (it, true)]) {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello()]);
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        if is_told {
            harness.line(user("one"));
        }
        let mut again = resumed(&harness, person);
        assert_eq!(entered(&again), ["one"], "{person:?}, told: {is_told}");
        filled(&mut again, None);
        again.lines(vec![
            user("one"),
            turn_start("t1"),
            turn_end("t1", "answer"),
        ]);
        again.advance(90_000);
        assert_eq!(enters(&again), 1, "once more is enough");
        // As its own `claude` ended, so its queue says.
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert_eq!(queue_texts(&harness), [queued("one")]);
    }
}

#[test]
fn in_a_crews_conversation_what_began_its_turn_does_not_go_in_again() {
    for person in CREWS {
        for held in [recorded("one"), turn_start("t1")] {
            let mut harness = crews(person);
            harness.lines(vec![ready(), hello()]);
            harness.send("k1", "one").ok();
            filled(&mut harness, None);
            harness.lines(vec![user("one"), held.clone()]);
            assert!(harness.conversation.waiting().is_empty(), "{held}");
            assert!(entered(&resumed(&harness, person)).is_empty(), "{held}");
        }
    }
}

/// The terminal showed a view of the CLI's own: the Enter did nothing, and the turn goes on without
/// them, as if it had read them.
#[test]
fn in_a_crews_conversation_what_the_cli_never_had_goes_in_again() {
    let looks = [None, Some(THERE), Some(GONE), Some(ELSE)];
    for (person, found) in CREWS
        .into_iter()
        .flat_map(|it| looks.map(|found| (it, found)))
    {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello(), turn_start("t1")]);
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        let step = json!({ "kind": "step", "model": "claude-opus-5-6", "effort": null });
        harness.lines(vec![event(step), text("t1", "b1", "On it.")]);
        if let Some(refusal) = found {
            looked(&mut harness, 5_000, refusal);
        }
        assert_eq!(
            entered(&resumed(&harness, person)),
            ["one"],
            "{person:?}, found: {found:?}"
        );
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert_eq!(queue_texts(&harness), [queued("one")]);
    }
}

/// Nor does a step that would have read it, had the CLI had it.
#[test]
fn in_a_crews_conversation_what_was_entered_again_is_held_until_it_is_read() {
    let step = event(json!({ "kind": "step", "model": "claude-opus-5-6", "effort": null }));
    for person in CREWS {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello(), turn_start("t1"), step.clone()]);
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.lines(vec![text("t1", "b1", "On it."), step.clone()]);
        harness.line(text("t1", "b2", "And on."));
        looked(&mut harness, 5_000, THERE);
        harness.advance(100);
        assert_eq!(enters(&harness), 2);
        harness.line(user("one"));
        assert_eq!(entered(&resumed(&harness, person)), ["one"], "{person:?}");
        harness.lines(vec![recorded("one"), step.clone()]);
        assert!(harness.conversation.waiting().is_empty(), "{person:?}");
    }
}

/// Its Enter did nothing in all its time, and then a turn of the CLI's own begins ahead of it:
/// what looks after that Enter alone holds it by now.
#[test]
fn in_a_crews_conversation_what_nothing_came_of_is_held_past_the_next_turn() {
    for person in CREWS {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello()]);
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.advance(20_000);
        assert!(says_it_started_no_turn(&harness), "{person:?}");
        harness.line(turn_start("task"));
        assert_eq!(entered(&resumed(&harness, person)), ["one"], "{person:?}");
        harness.fact(Fact::ProgramExited { is_failure: true });
        assert_eq!(queue_texts(&harness), [queued("one")], "{person:?}");
    }
    let mut harness = sent_with_picture(PersonMessages::NextStep);
    harness.advance(20_000);
    harness.line(turn_start("task"));
    assert!(harness.conversation.images_held().contains("p"));
}

/// Another `claude` starts in the same conversation, with an empty box.
#[test]
fn in_a_crews_conversation_what_the_claude_before_never_told_of_goes_into_the_next() {
    for person in CREWS {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello()]);
        harness.next_step("d1", "report").ok();
        filled(&mut harness, None);
        harness.advance(20_000);
        let mode = json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true });
        harness.command("m1", mode).ok();
        assert_eq!(queue_texts(&harness), [queued("report")], "{person:?}");
        harness.fact(Fact::ProgramExited { is_failure: false });
        harness.line(hello());
        filled(&mut harness, None);
        assert_eq!(enters(&harness), 2, "{person:?}");
    }
}

/// The first one's turn is slow to begin, and the second is entered meanwhile: the CLI reads it in
/// that turn, or begins the next with it.
#[test]
fn what_went_in_behind_another_prompt_is_held_for_one_turn_more() {
    let reads = [
        vec![recorded("two")],
        vec![turn_end("t1", "answer"), recorded("two"), turn_start("t2")],
        vec![turn_end("t1", "answer"), turn_start("t2")],
    ];
    for lines in reads {
        let mut harness = crews(PersonMessages::NextStep);
        harness.lines(vec![ready(), hello()]);
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        harness.line(user("one"));
        harness.advance(20_500);
        harness.send("k2", "two").ok();
        filled(&mut harness, None);
        harness.lines(vec![user("two"), recorded("one"), turn_start("t1")]);
        let waiting = harness.conversation.waiting();
        let keys: Vec<&str> = waiting.iter().map(|message| message.key.as_str()).collect();
        assert_eq!(keys, ["k2"], "{lines:?}");
        harness.lines(lines.clone());
        assert!(harness.conversation.waiting().is_empty(), "{lines:?}");
    }
}

/// What the daemon sent it follows by itself, and would send it a second time.
#[test]
fn in_a_crews_conversation_the_daemons_words_are_the_daemons_to_follow() {
    for person in CREWS {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello()]);
        harness.next_step("d1", "report").ok();
        filled(&mut harness, None);
        assert!(harness.conversation.waiting().is_empty(), "{person:?}");
        harness.fact(Fact::BridgeExited);
        assert!(queue_texts(&harness).is_empty(), "{person:?}");
    }
}

#[test]
fn in_a_crews_conversation_what_is_on_its_way_comes_back_in_its_order() {
    for person in CREWS {
        let mut harness = crews(person);
        harness.lines(vec![ready(), hello()]);
        harness.send("k1", "one").ok();
        filled(&mut harness, None);
        // A background task's end begins a turn ahead of it, and `two` goes into that.
        harness.lines(vec![turn_start("task"), user("one")]);
        harness.send("k2", "two").ok();
        filled(&mut harness, None);
        harness.send("k3", "three").ok();
        harness.send("k4", "four").ok();
        let kept: Vec<String> = harness
            .conversation
            .waiting()
            .into_iter()
            .map(|message| message.text)
            .collect();
        harness.fact(Fact::ProgramExited { is_failure: true });
        let left: Vec<String> = queue_texts(&harness)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(kept, ["one", "two", "three", "four"], "{person:?}");
        assert_eq!(left, kept, "{person:?}");
    }
}
