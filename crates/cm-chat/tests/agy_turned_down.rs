//! Messages for a turn that takes none: as long as a terminal has the conversation open, the relay
//! turns them down. They go behind the turn, in the order they were said.

mod agy_support;

use agy_support::Lab;
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::ConversationState;
use pretty_assertions::assert_eq;
use serde_json::json;

const ALL: u32 = u32::MAX;
const QUOTA: &str = "Error 429, Message: You exceeded your current quota, Status: \
                     RESOURCE_EXHAUSTED, Details: [map[retryDelay:900s]]";
const COLORS: [&str; 3] = ["Make it red.", "No, blue.", "Or green."];

/// A tool runs, and the next `count` messages for the turn are turned down.
fn at_work(person: PersonMessages, count: u32) -> Lab {
    let mut lab = Lab::of(person);
    lab.send("Go.");
    lab.agy.calls(&mut lab.talk, "make", false);
    lab.agy.turns_down(count);
    lab
}

/// The person says `words` for the turn that runs.
fn say(lab: &mut Lab, words: &str) {
    lab.talk.send_into_turn(words).expect("taken");
    lab.agy.serve(&mut lab.talk);
}

/// The app itself does.
fn tell(lab: &mut Lab, words: &str) {
    let key = words.replace([' ', '.'], "-");
    let taken = lab.talk.next_step(&key, words, Vec::new());
    taken.expect("taken");
    lab.agy.serve(&mut lab.talk);
}

/// The tool is done, and the model with it.
fn finish(lab: &mut Lab) {
    lab.agy.is_done(&mut lab.talk, "fine");
    lab.reply("Done.");
}

/// The person chooses another mode, and `agy` will not be set to it once the turn is over.
fn refuses_mode(lab: &mut Lab) {
    lab.talk.set_mode("plan").expect("a choice");
    lab.says("Done.");
    lab.agy.ends(&mut lab.talk);
    let mode = lab.talk.take_sent().pop().expect("the mode");
    assert_eq!(mode["method"], "session/set_mode");
    lab.talk.refuse(&mode["id"], -32603, "not now");
    lab.agy.serve(&mut lab.talk);
}

fn queue(lab: &mut Lab) -> Vec<String> {
    let mut picture = lab.talk.picture();
    picture.retain(|line| line.starts_with("queued "));
    picture
}

#[test]
fn they_go_in_the_order_they_were_said() {
    for person in [PersonMessages::AtOnce, PersonMessages::AfterTurn] {
        for (said, count) in [(2, 1), (2, ALL), (3, 1), (3, 2), (3, ALL)] {
            let mut lab = at_work(person, count);
            let said = &COLORS[..said];
            for words in said {
                say(&mut lab, words);
            }
            assert_eq!(lab.agy.asked(), ["Go."], "{person:?} {count}");
            assert_eq!(lab.agy.turned_down(), &said[..1], "it is asked once");
            assert_eq!(lab.talk.viewer.queue.len(), said.len());
            finish(&mut lab);
            let together = said.join("\n\n");
            assert_eq!(lab.agy.asked(), ["Go.", &together], "{person:?} {count}");
            assert_eq!(queue(&mut lab), Vec::<String>::new());
            lab.reply("As you like.");
            assert_eq!(lab.talk.state(), ConversationState::Idle);
            let rows = lab.talk.picture();
            let rows = rows.iter().filter(|line| line.starts_with("> "));
            assert_eq!(rows.count(), 2, "{person:?} {count}");
        }
    }
}

/// What waits with one that is turned down later was said behind it, though in between the app
/// said something as well.
#[test]
fn the_apps_own_come_behind_the_persons_and_mix_nothing_up() {
    let mut lab = at_work(PersonMessages::AtOnce, ALL);
    tell(&mut lab, "News.");
    assert_eq!(lab.agy.turned_down(), ["News."]);
    say(&mut lab, COLORS[0]);
    tell(&mut lab, "More news.");
    say(&mut lab, COLORS[1]);
    finish(&mut lab);
    lab.agy.turns_down(0);
    lab.reply("Blue.");
    lab.reply("I see.");
    let together = "Make it red.\n\nNo, blue.";
    let expected = ["Go.", together, "News.", "More news."];
    assert_eq!(lab.agy.asked(), expected);
}

/// Handed over before it is turned down, with another behind it.
#[test]
fn one_that_waits_already_stays_behind() {
    let mut lab = at_work(PersonMessages::AtOnce, ALL);
    let news = lab.talk.next_step("news", "News.", Vec::new());
    news.expect("taken");
    lab.talk.send(COLORS[0]).expect("taken");
    lab.agy.serve(&mut lab.talk);
    say(&mut lab, COLORS[1]);
    finish(&mut lab);
    lab.agy.turns_down(0);
    lab.reply("Blue.");
    let expected = ["Go.", "Make it red.\n\nNo, blue.", "News."];
    assert_eq!(lab.agy.asked(), expected);
}

/// Nor would a stop have it read any sooner: the terminal is open then as well.
#[test]
fn the_turn_is_not_stopped_for_them() {
    let mut lab = at_work(PersonMessages::AtOnce, ALL);
    say(&mut lab, COLORS[0]);
    say(&mut lab, COLORS[1]);
    lab.talk.advance(60_000);
    assert_eq!(lab.talk.last("session/cancel"), None);
    // The next turn takes them again, and is stopped for one that waits too long.
    finish(&mut lab);
    lab.agy.turns_down(0);
    lab.agy.calls(&mut lab.talk, "make more", false);
    say(&mut lab, COLORS[2]);
    assert_eq!(lab.agy.asked().last(), Some(&COLORS[2]));
    lab.talk.advance(13_000);
    assert!(lab.talk.last("session/cancel").is_some());
}

/// The app's own start no turn after the person's stop, whether they were turned down or the model
/// had not read them yet.
#[test]
fn the_apps_own_wait_behind_a_stop() {
    for count in [0, ALL] {
        let mut lab = at_work(PersonMessages::AtOnce, count);
        tell(&mut lab, "News.");
        lab.talk.stop().expect("a stop");
        lab.agy.serve(&mut lab.talk);
        lab.agy.turns_down(0);
        lab.talk.advance(600_000);
        lab.agy.serve(&mut lab.talk);
        assert!(lab.agy.is_at_rest(), "{count}");
        assert!(!lab.talk.engine.has_next());
        lab.send("On.");
        assert_eq!(lab.agy.asked().last(), Some(&"On."));
        lab.reply("I go on.");
        lab.reply("I see.");
        assert_eq!(lab.agy.asked().last(), Some(&"News."));
        assert_eq!(queue(&mut lab), Vec::<String>::new());
    }
}

/// The quota is used up in the turn: they wait for the person, who is not told of the second one
/// before the first.
#[test]
fn what_a_used_up_quota_keeps_goes_before_what_is_said_later() {
    for person in [PersonMessages::AtOnce, PersonMessages::AfterTurn] {
        for (count, is_over) in [(0, true), (ALL, true), (ALL, false)] {
            let mut lab = at_work(person, count);
            say(&mut lab, COLORS[0]);
            lab.agy.is_done(&mut lab.talk, "fine");
            let is_stuck = count == 0;
            lab.agy.fails(&mut lab.talk, QUOTA, is_stuck);
            lab.talk.advance(2_000);
            lab.agy.serve(&mut lab.talk);
            assert_eq!(
                queue(&mut lab),
                ["queued Make it red. failed"],
                "{person:?}"
            );
            let before = lab.agy.asked().len();
            if is_over {
                lab.talk.advance(1_000_000);
            }
            lab.talk.send_into_turn(COLORS[1]).expect("taken");
            lab.agy.serve(&mut lab.talk);
            if !is_over {
                let waits = ["queued Make it red. failed", "queued No, blue."];
                assert_eq!(queue(&mut lab), waits, "{person:?}");
                assert_eq!(lab.agy.asked().len(), before);
                lab.talk.advance(1_000_000);
                lab.talk.command(json!({ "kind": "retry" })).expect("sent");
                lab.agy.serve(&mut lab.talk);
            }
            let after = &lab.agy.asked()[before..];
            assert_eq!(after, ["Make it red.\n\nNo, blue."], "{person:?} {count}");
        }
    }
}

/// They are what they were once they wait for the person no more: what is said after that goes
/// behind them, whatever had them go.
#[test]
fn what_was_kept_goes_before_what_is_said_after_it() {
    for person in [PersonMessages::AtOnce, PersonMessages::AfterTurn] {
        for way in ["retry", "send", "take back"] {
            let mut lab = at_work(person, ALL);
            if way == "take back" {
                say(&mut lab, "Never mind.");
            }
            say(&mut lab, COLORS[0]);
            lab.agy.is_done(&mut lab.talk, "fine");
            if way == "take back" {
                refuses_mode(&mut lab);
            } else {
                lab.agy.fails(&mut lab.talk, QUOTA, false);
            }
            // The app's own waits for nobody, and goes meanwhile.
            tell(&mut lab, "News.");
            assert_eq!(lab.agy.asked(), ["Go.", "News."], "{person:?} {way}");
            if way == "take back" {
                let entry = lab.talk.viewer.queue[0].id.clone();
                let taken = lab
                    .talk
                    .command(json!({ "kind": "unqueue", "entry": entry }));
                taken.expect("taken back");
            }
            say(&mut lab, COLORS[1]);
            if way == "retry" {
                lab.talk.command(json!({ "kind": "retry" })).expect("sent");
            } else if way == "send" {
                lab.talk.advance(1_000_000);
                lab.talk.send("And hurry.").expect("taken");
            }
            say(&mut lab, COLORS[2]);
            for _ in 0..3 {
                if lab.agy.is_running() {
                    lab.reply("I see.");
                }
            }
            let heard = lab.agy.asked()[2..].join("\n\n");
            let places = COLORS.map(|words| heard.find(words).expect(words));
            assert!(places.is_sorted(), "{person:?} {way}: {heard}");
            assert_eq!(queue(&mut lab), Vec::<String>::new());
        }
    }
}

/// The turn was over with an error as the message came, and then a command ends that the model
/// hears of: what it says to that is a turn of its own, and nothing of it is missing.
#[test]
fn what_the_model_says_next_is_heard_where_the_turn_was_over_by_then() {
    for person in [PersonMessages::AtOnce, PersonMessages::AfterTurn] {
        let mut lab = Lab::of(person);
        lab.send("Go.");
        lab.agy.calls(&mut lab.talk, "server", false);
        lab.agy.goes_behind(false);
        lab.agy.is_woken();
        lab.agy.turns_down(ALL);
        lab.talk.send_into_turn(COLORS[0]).expect("taken");
        let error = "the moon is in the way";
        lab.agy.fails(&mut lab.talk, error, false);
        lab.agy.behind_is_done(&mut lab.talk, 0, "bye");
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.agy.turned_down(), [COLORS[0]], "{person:?}");
        lab.agy.turns_down(0);
        lab.agy.says(&mut lab.talk, "It is over.");
        assert_eq!(lab.talk.state(), ConversationState::Replying, "{person:?}");
        lab.agy.count(&mut lab.talk);
        lab.agy.ends(&mut lab.talk);
        for _ in 0..3 {
            lab.talk.advance(2_000);
            lab.agy.serve(&mut lab.talk);
            if lab.agy.is_running() {
                lab.reply("Red.");
            }
        }
        assert_eq!(lab.agy.asked(), ["Go.", COLORS[0]], "{person:?}");
        let rows = lab.rows();
        let said = rows.iter().filter(|row| row.ends_with("said It is over."));
        assert_eq!(said.count(), 1, "{person:?} {rows:#?}");
        let mut lab = lab.taken_up();
        assert_eq!(lab.rows(), rows, "{person:?}");
    }
}

/// The mode they were to go in is refused: they go in no other by themselves.
#[test]
fn what_was_to_go_in_another_mode_waits() {
    for person in [PersonMessages::AtOnce, PersonMessages::AfterTurn] {
        let mut lab = at_work(person, ALL);
        say(&mut lab, COLORS[0]);
        lab.agy.is_done(&mut lab.talk, "fine");
        refuses_mode(&mut lab);
        let waits = ["queued Make it red. failed"];
        assert_eq!(lab.agy.asked(), ["Go."], "{person:?}");
        assert_eq!(queue(&mut lab), waits, "{person:?}");
        // Nor along with what the app itself says.
        tell(&mut lab, "News.");
        lab.reply("I see.");
        assert_eq!(lab.agy.asked(), ["Go.", "News."], "{person:?}");
        assert_eq!(queue(&mut lab), waits, "{person:?}");
        assert_eq!(lab.talk.state(), ConversationState::Idle);
        say(&mut lab, COLORS[1]);
        let expected = ["Go.", "News.", "Make it red.\n\nNo, blue."];
        assert_eq!(lab.agy.asked(), expected, "{person:?}");
    }
}

/// Why the person said no to a subagent goes first of all, and mixes up nothing behind it.
#[test]
fn a_reason_that_goes_first_leaves_the_rest_in_order() {
    let mut lab = at_work(PersonMessages::AtOnce, ALL);
    say(&mut lab, COLORS[0]);
    let call = "00000000-0000-4000-8000-0000000000aa:call-1";
    lab.talk.asks("1", call, "rm -r old");
    lab.talk.answers("deny", Some("Not that folder."));
    say(&mut lab, COLORS[1]);
    finish(&mut lab);
    lab.reply("I see.");
    let expected = ["Go.", "Not that folder.", "Make it red.\n\nNo, blue."];
    assert_eq!(lab.agy.asked(), expected);
}

/// The terminal is closed by now, and the person has it told once more.
#[test]
fn one_that_waits_is_told_when_the_person_says_so() {
    for person in [PersonMessages::AtOnce, PersonMessages::AfterTurn] {
        let mut lab = at_work(person, 2);
        say(&mut lab, COLORS[0]);
        // As any that waits for the turn's end: the person may have it told now.
        assert_eq!(queue(&mut lab), ["queued Make it red."], "{person:?}");
        lab.talk.send(COLORS[1]).expect("taken");
        for _ in 0..2 {
            lab.talk
                .desktop(json!({ "kind": "tellNow" }))
                .expect("told");
            lab.agy.serve(&mut lab.talk);
        }
        let expected = ["Go.", "Make it red.\n\nNo, blue."];
        assert_eq!(lab.agy.asked(), expected, "{person:?}");
        assert!(lab.agy.has_joined());
    }
}
