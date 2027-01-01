//! What a conversation held before: `agy` tells it again whenever it is loaded, without names,
//! times, images or how a turn went.

mod agy_support;

use std::time::{Duration, Instant};

use agy_support::{Lab, SESSION, Talk, at, config, image, line_of, opened};
use cm_chat::agy::past::{AgyPast, AgyPastReader, AgyTimes};
use cm_chat::agy::{AgyConfig, AgyFact, AgyStart};
use cm_chat_proto::{ChatItem, ItemBody};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// Longer than what goes on by itself is waited for.
const QUIET: i64 = 2_000;

fn different_turns() -> Lab {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.send("Use a tool.");
    lab.agy.says(&mut lab.talk, "I will.");
    lab.run("make");
    lab.reply("Made.");
    lab.send("Ask me.");
    lab.agy.calls(&mut lab.talk, "rm -r old", true);
    lab.talk.answers("deny", Some("Not that one."));
    lab.agy.serve(&mut lab.talk);
    lab.reply("As you like.");
    lab.send("Stop at once.");
    lab.agy.says(&mut lab.talk, "Once upon");
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    lab.send("Break.");
    let error = "Error 429, Message: You exceeded your current quota, Status: RESOURCE_EXHAUSTED";
    lab.agy.fails(&mut lab.talk, error, false);
    lab.send("Join.");
    lab.agy.calls(&mut lab.talk, "sleep 5", false);
    lab.talk
        .next_step("joins", "And hurry.", Vec::new())
        .expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.is_done(&mut lab.talk, "slept");
    lab.reply("Hurried.");
    lab
}

#[test]
fn what_comes_back_is_what_there_was() {
    let mut lab = different_turns();
    let before = lab.rows();
    assert!(before.len() > 20, "{before:#?}");
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
    // And once more, by what the second engine kept.
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
}

/// `agy` says no word of a step that it was stopped in.
#[test]
fn what_was_said_until_a_stop_is_there_again() {
    let mut lab = Lab::new();
    let stop = |lab: &mut Lab| {
        lab.talk.stop().expect("a stop");
        lab.agy.serve(&mut lab.talk);
    };
    lab.turn("First.", "One.");
    lab.send("Use a tool.");
    lab.agy.says(&mut lab.talk, "I will.");
    lab.run("make");
    lab.agy.says(&mut lab.talk, "Half of ");
    lab.agy.says(&mut lab.talk, "what it made");
    stop(&mut lab);
    // Pictures alone are told as nothing either, and stand behind that.
    let look = lab.talk.send_as("look", "", vec![image("img-1")]);
    look.expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.says(&mut lab.talk, "A ca");
    stop(&mut lab);
    lab.turn("Next.", "Here.");
    // By itself, and nothing but that.
    lab.starts("job", true);
    lab.agy.is_woken();
    lab.agy.says(&mut lab.talk, "I look aga");
    stop(&mut lab);
    lab.talk.advance(QUIET);
    lab.turn("Last.", "Bye.");
    let before = lab.rows();
    let halves = ["Half of what it made", "A ca", "I look aga"];
    for half in halves {
        let shown = before.iter().filter(|row| row.contains(half));
        assert_eq!(shown.count(), 1, "{half}: {before:#?}");
    }
    for _ in 0..2 {
        lab = lab.taken_up();
        assert_eq!(lab.rows(), before);
    }
    assert!(
        !lab.agy
            .past()
            .iter()
            .any(|told| halves.iter().any(|half| told.to_string().contains(half)))
    );
}

/// The app is gone in the midst of an answer, and the program ends with it as if it were stopped:
/// what the daemon wrote down by then is there.
#[test]
fn what_was_said_until_the_app_was_gone_is_there_again() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.send("Second.");
    lab.agy.says(&mut lab.talk, "Half of it");
    assert!(lab.talk.engine.is_saying());
    lab.agy.is_stopped();
    let mut lab = lab.killed();
    let expected = [
        "> First.",
        "said One.",
        "end done 10",
        "> Second.",
        "said Half of it",
        "notice turn_interrupted",
        "end stopped 0",
        "-- idle",
    ];
    assert_eq!(lab.talk.picture(), expected);
    lab.turn("Third.", "Three.");
    let before = lab.rows();
    assert_eq!(lab.taken_up().rows(), before);
}

/// Where a copy that is to leave the message out, or going back to it, ends: whoever shows the
/// message offers these only where it says so.
#[test]
fn a_message_says_what_stands_before_it() {
    let said_of = |items: &[ChatItem]| -> Vec<(String, Option<String>)> {
        let said = items.iter().filter_map(|item| match &item.body {
            ItemBody::User { reference, .. } => Some((item.id.clone(), reference.clone())),
            _ => None,
        });
        said.collect()
    };
    let mut lab = different_turns();
    // The model said nothing in this one: only the next answer tells what stands before it.
    lab.send("Stop now.");
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    lab.send("Go on.");
    let is_known = |lab: &Lab| {
        said_of(&lab.talk.items())
            .pop()
            .expect("a message")
            .1
            .is_some()
    };
    assert!(!is_known(&lab));
    lab.reply("I go on.");
    assert!(is_known(&lab), "the viewers are told");
    lab.talk.check();
    let before = said_of(&lab.talk.items());
    assert_eq!(before[0].1.as_deref(), Some("beginning"));
    for (id, reference) in &before {
        assert_eq!(lab.talk.engine.reference_of(id), reference.as_deref());
    }
    // One that joined a turn begins none, and one that was stopped has nothing behind it.
    let unknown = before.iter().filter(|(_, reference)| reference.is_none());
    assert_eq!(unknown.count(), 2, "{before:#?}");
    let kept = lab.talk.past.page(None, None).expect("the past").items;
    assert_eq!(said_of(&kept), before);
    let lab = lab.taken_up();
    let after = said_of(&lab.talk.items());
    let known = |said: &[(String, Option<String>)]| -> Vec<(String, Option<String>)> {
        said.iter()
            .filter(|(_, reference)| reference.is_some())
            .cloned()
            .collect()
    };
    assert_eq!(known(&after), known(&before));
    let read = lab.talk.past.page(None, None).expect("the past").items;
    assert_eq!(said_of(&read), after);
}

/// Whoever has it told without an engine reads what an engine reads.
#[test]
fn it_is_read_without_an_engine_too() {
    let lab = different_turns();
    let mut reader = AgyPastReader::new(&[]);
    reader.take(&json!({ "sessionId": SESSION }));
    let empty = reader.bytes();
    for update in lab.agy.past() {
        reader.take(&json!({ "sessionId": SESSION, "update": update }));
    }
    assert!(reader.bytes() > empty);
    let read = reader.finish(&lab.talk.said, AgyTimes::default());
    let lab = lab.taken_up();
    let items = |past: &AgyPast| -> Vec<String> {
        let items = past.turns.iter().flat_map(|turn| &turn.items);
        let row = |item: &ChatItem| format!("{} {} {}", item.id, item.at, line_of(item));
        items.map(row).collect()
    };
    assert!(items(&read.past).len() > 20);
    assert_eq!(items(&read.past), items(&lab.talk.past));
    assert_eq!(read.said.len(), 8, "{:#?}", read.said);
}

/// Nothing was kept, as of a conversation begun elsewhere: the names are the same every time.
#[test]
fn messages_nobody_kept_anything_of_have_names_that_last() {
    let lab = different_turns();
    let names = |lab: &Lab| -> Vec<String> {
        let items = lab.talk.items();
        items.into_iter().map(|item| item.id).collect()
    };
    let anew = |talk: Talk| {
        let start = AgyStart::Resume {
            session: SESSION.to_owned(),
        };
        Talk::starting_at(talk.now, config(start))
    };
    let lab = lab.with(anew);
    let first = names(&lab);
    assert!(first.iter().any(|id| id.starts_with("asked-")), "{first:?}");
    let mut lab = lab.with(anew);
    assert_eq!(names(&lab), first);
    // And they are the same still after more was said.
    lab.turn("One more.", "Yes.");
    let lab = lab.taken_up();
    assert_eq!(names(&lab)[..first.len()], first[..]);
}

/// The same words said three times: each has its own time and its own pictures.
#[test]
fn the_same_words_are_told_apart_by_their_order() {
    let mut lab = Lab::new();
    let mut expected = Vec::new();
    for count in 0..3 {
        lab.talk.advance(100_000);
        let images = (0..count).map(|index| image(&format!("img-{count}-{index}")));
        let images: Vec<_> = images.collect();
        let key = format!("look-{count}");
        lab.talk
            .send_as(&key, "Look.", images.clone())
            .expect("taken");
        expected.push((at(lab.talk.now), images));
        lab.agy.serve(&mut lab.talk);
        lab.reply("I see.");
    }
    let lab = lab.taken_up();
    let items = lab.talk.items();
    let told: Vec<_> = items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::User { images, .. } => Some((item.at, images.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(told, expected);
}

/// `agy` tells nothing of a message that is all pictures.
#[test]
fn a_message_without_words_is_put_where_it_stood() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.talk
        .send_as("look", "", vec![image("img-1")])
        .expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.reply("A cat.");
    lab.turn("Last.", "Three.");
    let before = lab.rows();
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
    assert_eq!(
        lab.talk.picture(),
        [
            "> First.",
            "said One.",
            "end done 10",
            "> [image]",
            "said A cat.",
            "end done 10",
            "> Last.",
            "said Three.",
            "end done 10",
            "-- idle",
        ]
    );
}

/// Between two turns of which the first ended with a tool, and the second with an error.
#[test]
fn pictures_alone_stand_behind_what_was_told_before_them() {
    let mut lab = Lab::new();
    lab.send("Clean up.");
    lab.agy.calls(&mut lab.talk, "rm -r old", true);
    lab.talk.answers("deny", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk
        .send_as("look", "", vec![image("img-1")])
        .expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.says(&mut lab.talk, "A cat");
    lab.agy
        .fails(&mut lab.talk, "the moon is in the way", false);
    lab.turn("Last.", "Three.");
    let before = lab.rows();
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
}

/// The turn it was for ended in an error before the model read it, and it began one of its own.
#[test]
fn a_message_that_crossed_an_error_is_known_again() {
    let mut lab = Lab::new();
    lab.send("Go.");
    lab.agy.calls(&mut lab.talk, "make", false);
    lab.talk.send_into_turn("And hurry.").expect("taken");
    lab.agy.is_done(&mut lab.talk, "fine");
    lab.agy
        .fails(&mut lab.talk, "the moon is in the way", false);
    lab.agy.serve(&mut lab.talk);
    lab.reply("I do.");
    let rows = lab.rows();
    let own = rows.iter().filter(|row| row.contains(" > And hurry."));
    assert_eq!(own.count(), 1, "{rows:#?}");
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), rows);
}

/// What `agy` has words of its own for, or whatever the service had it say; and the notice of it.
const TOLD: [(&str, &str); 10] = [
    (
        "⚠ There was a network issue connecting to the server, please try again.",
        "Connection lost · There was a network issue connecting to the server, please try again.",
    ),
    (
        "⚠ Our servers are experiencing high traffic right now, please try again in a minute. \
         (agent executor error: Error 429, Message: You have exhausted your capacity on this \
         model. Your quota will reset after 30s.)",
        "Overloaded · Our servers are experiencing high traffic right now, please try again in a \
         minute. (agent executor error: Error 429, Message: You have exhausted your capacity on \
         this model. Your quota will reset after 30s.)",
    ),
    (
        "⚠ Our servers are experiencing high traffic right now, please try again in a minute. \
         (agent executor error: Error 429, Message: You have exhausted your capacity on this \
         model. Your quota will reset after 1h0m0s.)",
        "Our servers are experiencing high traffic right now, please try again in a minute. (agent \
         executor error: Error 429, Message: You have exhausted your capacity on this model. Your \
         quota will reset after 1h0m0s.) kind=usage_limit",
    ),
    (
        "⚠ You have exhausted your quota on this model.",
        "You have exhausted your quota on this model. kind=usage_limit",
    ),
    (
        "⚠ Your AI credits balance is too low to continue.",
        "Your AI credits balance is too low to continue. kind=usage_limit",
    ),
    (
        "⚠ This service has been disabled in this account for violation of Terms of Service.\n\n\
         Submit Appeal: https://example.com/appeal",
        "This service has been disabled in this account for violation of Terms of Service.\n\n\
         Submit Appeal: https://example.com/appeal kind=suspended page=https://example.com/appeal",
    ),
    (
        "⚠ Request had invalid authentication credentials.",
        "Request had invalid authentication credentials. kind=signed_out",
    ),
    (
        "⚠ API key not valid.",
        "API key not valid. kind=key_refused",
    ),
    ("⚠ Verification Required", "Verification Required"),
    ("⚠ Overloaded · x", "⚠ Overloaded · x"),
];

#[test]
fn an_error_in_words_is_known_again() {
    for (said, _) in TOLD {
        let mut lab = Lab::new();
        lab.send("Go.");
        lab.says("I look.");
        lab.run("make");
        lab.agy.fails(&mut lab.talk, said, false);
        let rows = lab.rows();
        let count = |part: &str| rows.iter().filter(|row| row.contains(part)).count();
        let counts = ["turn_error", " end error ", " said ⚠ "].map(count);
        assert_eq!(counts, [1, 1, 0], "{rows:#?}");
        let mut lab = lab.taken_up();
        assert_eq!(lab.rows(), rows);
    }
    // The service counted this one.
    let mut lab = Lab::new();
    lab.turn("What does it say?", "\n⚠ Mind the gap.\n");
    let rows = lab.rows();
    assert!(rows[1].contains(" said ⚠ Mind the gap."), "{rows:#?}");
    assert_eq!(lab.taken_up().rows(), rows);
}

/// Said in a terminal: this app kept nothing of it.
#[test]
fn an_error_in_words_is_known_where_nothing_was_kept() {
    let asked = |words: &str| {
        json!({
            "sessionUpdate": "user_message_chunk",
            "content": { "type": "text", "text": words },
        })
    };
    let answered = |step: u64, words: &str| {
        json!({
            "sessionUpdate": "agent_message_chunk",
            "messageId": format!("step-{step}"),
            "content": { "type": "text", "text": words },
        })
    };
    let lines = |told: &[Value]| -> Vec<String> {
        let mut reader = AgyPastReader::new(&[]);
        for update in told {
            reader.take(&json!({ "update": update }));
        }
        let past = reader.finish(&[], AgyTimes::default()).past;
        let items = past.turns.iter().flat_map(|turn| &turn.items);
        items.map(line_of).collect()
    };
    for (said, notice) in TOLD {
        let told = [
            asked("Go."),
            answered(1, "I look."),
            answered(3, &format!("\n{said}\n")),
            asked("And now?"),
            // As the model says it.
            answered(5, said),
        ];
        let notice = format!("notice turn_error detail={notice}");
        let quoted = format!("said {said}");
        let expected = [
            "> Go.",
            "said I look.",
            &notice,
            "end error 0",
            "> And now?",
            &quoted,
            "end unknown 0",
        ];
        assert_eq!(lines(&told), expected);
    }
}

/// All that came of it is an error, and no end followed that.
#[test]
fn an_error_stays_with_the_picture_alone_it_came_of() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    let taken = lab.talk.send_as("one", "", vec![image("img-1")]);
    taken.expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.fails(&mut lab.talk, "the moon is in the way", true);
    lab.talk.advance(15_000);
    lab.agy.serve(&mut lab.talk);
    assert!(lab.talk.last("session/cancel").is_some());
    // It stands there once it could no longer be turned down, and is read again as sent.
    let rows_of = |lab: &mut Lab| -> Vec<String> {
        let rows = lab.rows();
        rows.iter()
            .map(|row| row.replace(" @61000 ", " @60000 "))
            .collect()
    };
    let rows = rows_of(&mut lab);
    assert!(
        rows.iter().any(|row| row.contains("turn_error")),
        "{rows:#?}"
    );
    let mut lab = lab.taken_up();
    assert_eq!(rows_of(&mut lab), rows);
}

#[test]
fn a_long_past_is_read_at_once() {
    let mut lab = Lab::new();
    for turn in 0..3_000 {
        lab.send(&format!("Message {}.", turn % 7));
        lab.run("make");
        lab.reply("Made.");
    }
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayExited);
    let started = Instant::now();
    let mut lab = lab.with(Talk::taken_up);
    let took = started.elapsed();
    assert!(took < Duration::from_secs(20), "{took:?}");
    println!("3000 turns in {took:?}");
    let all = lab.rows();
    assert_eq!(all.len(), 3_000 * 4);
    lab.turn("One more.", "Yes.");
    assert_eq!(lab.rows()[..all.len()], all[..]);
}

/// While one turn goes on and on, what memory lets go of is read from what was told to the past.
#[test]
fn all_of_a_turn_that_runs_for_long_can_be_read() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.send("Go on.");
    let mut expected = lab.rows();
    let mut count = 0;
    while expected.len() < 6_000 {
        count += 1;
        lab.agy.says(&mut lab.talk, &format!("Part {count}."));
        lab.run(&format!("make {count}"));
        if count % 397 == 0 {
            let all = lab.rows();
            assert_eq!(all[..expected.len()], expected[..], "after {count}");
            assert_eq!(all.len(), 4 + count * 2);
            expected = all;
        }
        if count > 3_200 {
            break;
        }
    }
    assert!(count > 2_000);
    lab.reply("All made.");
    let all = lab.rows();
    assert_eq!(all[..expected.len()], expected[..]);
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), all);
}

/// The program went away in the midst of it: what it had is not sent again.
#[test]
fn a_message_that_was_heard_does_not_go_twice() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    // Taken by the program, which then broke before a word came of it.
    lab.send("Second.");
    let lab = lab.taken_up();
    assert_eq!(lab.agy.asked(), ["First.", "Second."]);
    assert_eq!(lab.talk.viewer.queue, []);
    // Broken before it read it: that goes.
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.talk.send("Second.").expect("taken");
    lab.talk.take_sent();
    let mut lab = lab.taken_up();
    assert_eq!(lab.agy.asked(), ["First.", "Second."]);
    lab.reply("Two.");
    assert_eq!(
        lab.talk.picture(),
        [
            "> First.",
            "said One.",
            "end done 10",
            "> Second.",
            "said Two.",
            "end done 10",
            "-- idle",
        ]
    );
}

/// Written to a program that was gone already, it goes to the next one, in the row it has.
#[test]
fn a_message_no_program_read_goes_again_and_stands_there_once() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.dies();
    lab.talk.send("Second.").expect("taken");
    lab.talk.take_sent();
    lab.talk.fact(AgyFact::RelayOpened);
    assert_eq!(lab.talk.viewer.queue, [], "it stands in the conversation");
    lab.agy.serve(&mut lab.talk);
    lab.reply("Two.");
    let expected = [
        "> First.",
        "said One.",
        "end done 10",
        "> Second.",
        "said Two.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(lab.talk.picture(), expected);
    assert_eq!(lab.agy.asked(), ["First.", "Second."]);
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.picture(), expected);
}

#[test]
fn the_same_words_as_before_are_not_taken_for_what_no_program_read() {
    let mut lab = Lab::new();
    // `agy` has no word of it, so the messages cannot be told apart by counting them.
    lab.talk
        .send_as("look", "", vec![image("img-1")])
        .expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.reply("A cat.");
    lab.turn("Go on.", "One.");
    lab.agy.dies();
    lab.talk.send("Go on.").expect("taken");
    lab.talk.take_sent();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Go on.", "Go on."]);
    lab.reply("Two.");
    let expected = [
        "> [image]",
        "said A cat.",
        "end done 10",
        "> Go on.",
        "said One.",
        "end done 10",
        "> Go on.",
        "said Two.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(lab.talk.picture(), expected);
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.picture(), expected);
}

/// Stopped before the program read it, and the program is gone: `agy` has nothing of it.
#[test]
fn a_message_stopped_before_it_was_read_keeps_its_words() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.talk.send("Second.").expect("taken");
    lab.talk.take_sent();
    lab.talk.stop().expect("a stop");
    let mut lab = lab.taken_up();
    lab.turn("Third.", "Three.");
    let expected = [
        "> First.",
        "said One.",
        "end done 10",
        "> Second.",
        "notice turn_stopped",
        "end stopped 0",
        "> Third.",
        "said Three.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(lab.talk.picture(), expected);
    assert_eq!(lab.agy.asked(), ["First.", "Third."], "it was stopped");
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.picture(), expected);
}

/// The stop comes while the next program opens.
#[test]
fn a_stop_holds_for_a_message_that_was_to_go_again() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.dies();
    lab.talk.send("Second.").expect("taken");
    lab.talk.take_sent();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["First."]);
    assert_eq!(
        lab.talk.picture()[3..],
        [
            "> Second.",
            "notice turn_stopped",
            "end stopped 0",
            "-- idle",
        ]
    );
}

/// What was said into a turn whose program broke: `agy` has it, and nobody answered it.
/// `agy` has nothing of one it turned away: the same words later are never taken for it.
#[test]
fn one_that_was_turned_away_is_not_looked_for() {
    let mut lab = Lab::new();
    lab.send("Go.");
    lab.agy.says(&mut lab.talk, "I look.");
    lab.talk
        .next_step("joins", "Yes.", Vec::new())
        .expect("taken");
    lab.agy.calls(&mut lab.talk, "rm -r old", true);
    lab.agy.serve(&mut lab.talk);
    let away = lab.talk.said.iter().filter(|said| said.is_unheard);
    let away: Vec<&str> = away.map(|said| said.print.as_str()).collect();
    assert_eq!(away, [""]);
    lab.talk.answers("allow", None);
    lab.agy.serve(&mut lab.talk);
    lab.agy.is_done(&mut lab.talk, "gone");
    lab.reply("It is gone.");
    lab.agy.serve(&mut lab.talk);
    lab.reply("Yes what?");
    let before = lab.rows();
    assert_eq!(lab.taken_up().rows(), before);
}

#[test]
fn a_message_that_joined_a_turn_that_broke_stands_behind_its_end() {
    let mut lab = Lab::new();
    lab.send("Go.");
    lab.agy.calls(&mut lab.talk, "sleep 9", false);
    lab.talk
        .next_step("joins", "Quick!", Vec::new())
        .expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    let expected = [
        "> Go.",
        "Bash sleep 9: stopped",
        "notice turn_interrupted",
        "end stopped 10",
        "> Quick!",
        "notice turn_interrupted",
        "end stopped 0",
        "-- idle",
    ];
    assert_eq!(lab.talk.picture(), expected);
    let mut lab = lab.taken_up();
    assert_eq!(lab.talk.picture(), expected);
}

/// The same engine goes on with another program.
#[test]
fn another_program_goes_on_where_the_one_before_broke() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.send("Second.");
    lab.agy.says(&mut lab.talk, "Half");
    lab.agy.dies();
    lab.talk.send("Third.").expect("taken");
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    lab.reply("Three.");
    let before = lab.rows();
    assert_eq!(
        lab.talk.picture(),
        [
            "> First.",
            "said One.",
            "end done 10",
            "> Second.",
            "said Half",
            "notice turn_interrupted",
            "end stopped 0",
            "> Third.",
            "said Three.",
            "end done 10",
            "-- idle",
        ]
    );
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), before);
}

/// A copy has the names, times and pictures of the one it is made from.
#[test]
fn a_fork_keeps_what_was_known() {
    let mut lab = different_turns();
    let before = lab.rows();
    let said = lab.talk.said.clone();
    let mut lab = lab.with(|talk| {
        let start = AgyStart::Fork {
            session: SESSION.to_owned(),
            before: None,
        };
        let config = AgyConfig {
            said,
            ..config(start)
        };
        Talk::starting_at(talk.now, config)
    });
    assert_eq!(lab.rows(), before);
}

/// Told by the App to stop, and the App itself was gone before `agy` answered: it does not go.
#[test]
fn a_stop_holds_when_the_app_is_gone_with_it() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.talk.send("Second.").expect("taken");
    lab.talk.take_sent();
    lab.talk.stop().expect("a stop");
    let mut lab = lab.killed();
    assert_eq!(lab.agy.asked(), ["First."], "it was stopped");
    assert_eq!(lab.talk.viewer.queue, []);
    lab.turn("Third.", "Three.");
    let expected = [
        "> Second.",
        "notice turn_interrupted",
        "end stopped 0",
        "> Third.",
        "said Three.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(lab.talk.picture()[3..], expected);
}

/// The program is gone each time it is given the message, before anything of that is kept.
#[test]
fn a_message_that_ends_every_program_waits_for_the_person() {
    let given = |talk: &mut Talk| {
        let is_it = |line: &&Value| line["params"]["prompt"][0]["text"] == "Crash.";
        talk.take_sent().iter().filter(is_it).count()
    };
    for is_killed in [false, true] {
        let mut lab = Lab::new();
        lab.turn("First.", "One.");
        lab.talk.send("Crash.").expect("taken");
        let mut went = 0;
        for _ in 0..10 {
            went += given(&mut lab.talk);
            if is_killed {
                lab.talk = lab.talk.taken_up();
            }
            lab.talk.fact(AgyFact::RelayOpened);
            opens_with_one_turn(&mut lab.talk);
        }
        went += given(&mut lab.talk);
        assert_eq!(went, 2, "killed: {is_killed}");
        let expected = [
            "> Crash.",
            "notice turn_interrupted",
            "end stopped 0",
            "queued Crash. failed",
            "-- idle",
        ];
        // Another engine has no row for what is nowhere in the past.
        let expected = &expected[if is_killed { 3 } else { 0 }..];
        assert_eq!(lab.talk.picture()[3..], *expected);
        let retry = lab.talk.command(json!({ "kind": "retry" }));
        retry.expect("the person's word");
        assert_eq!(given(&mut lab.talk), 1);
        assert_eq!(lab.talk.viewer.queue, []);
    }
}

/// It opens, and has nothing of what came after the first turn.
fn opens_with_one_turn(talk: &mut Talk) {
    let begin = talk.last("initialize").expect("a beginning");
    talk.answer(&begin["id"], json!({ "protocolVersion": 1 }));
    let load = talk.last("session/load").expect("a load");
    talk.update(json!({
        "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "First." },
    }));
    talk.says(0, "One.");
    talk.answer(&load["id"], opened(SESSION));
    talk.take_sent();
    let mode = talk.last("session/set_mode").expect("a mode");
    talk.answer(&mode["id"], json!({}));
}

const BIG: &str = "/home/lab/work/big.txt";

/// `agy` tells the whole of a file before and after with every change.
fn writes_big_file(talk: &mut Talk, count: usize) -> usize {
    let old = "a line of a big file\n".repeat(9_000);
    let new = format!("{old}more {count}\n");
    let size = old.len() + new.len();
    talk.update(json!({
        "sessionUpdate": "tool_call", "toolCallId": format!("edit-{count}"), "name": "edit_file",
        "title": "Edit", "kind": "edit", "status": "completed",
        "rawInput": { "Path": BIG, "Target": "a", "Replacement": "b" },
        "content": [{ "type": "diff", "path": BIG, "oldText": old, "newText": new }],
    }));
    talk.log.clear();
    size
}

#[test]
fn a_turn_that_writes_big_files_does_not_hold_them() {
    let mut lab = Lab::new();
    lab.send("Go.");
    let before = lab.talk.engine.approx_bytes();
    for count in 0..100 {
        lab.says("Next.");
        writes_big_file(&mut lab.talk, count);
    }
    let held = lab.talk.engine.approx_bytes() - before;
    assert!(held < 1_000_000, "{held}");
    let last = lab.talk.picture();
    assert_eq!(last[last.len() - 2], "Edit big.txt: done");
    lab.reply("Done.");
    let picture = lab.talk.picture();
    let end = &picture[picture.len() - 2];
    assert!(end.ends_with(BIG), "{end}");
}

#[test]
fn a_past_with_big_files_is_not_held_while_it_is_read() {
    let mut talk = Talk::new(config(AgyStart::Resume {
        session: SESSION.to_owned(),
    }));
    talk.fact(AgyFact::RelayOpened);
    let begin = talk.last("initialize").expect("a beginning");
    talk.answer(&begin["id"], json!({ "protocolVersion": 1 }));
    let before = talk.engine.approx_bytes();
    let mut told = 0;
    for count in 0..200 {
        let ask = json!({ "type": "text", "text": format!("Message {count}.") });
        talk.update(json!({ "sessionUpdate": "user_message_chunk", "content": ask }));
        told += writes_big_file(&mut talk, count);
    }
    let held = talk.engine.approx_bytes() - before;
    // Small, and yet all that is there is counted.
    assert!((50_000..2_000_000).contains(&held), "{held} of {told}");
    let load = talk.last("session/load").expect("a load");
    talk.answer(&load["id"], opened(SESSION));
    let rows = talk.everything().iter().map(line_of).collect::<Vec<_>>();
    let edits = rows.iter().filter(|row| *row == "Edit big.txt: done");
    assert_eq!(edits.count(), 200);
}
