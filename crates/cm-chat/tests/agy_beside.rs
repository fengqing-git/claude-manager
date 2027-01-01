//! The person goes on with a conversation somewhere else, as with `agy` in a terminal, while a
//! program of this app has it open: that one is given nothing more, and the next reads it anew.

mod agy_support;

use agy_support::{Lab, SESSION, image};
use cm_chat::agy::AgyFact;
use pretty_assertions::assert_eq;

const NOTICE: &str = "notice agy_written_beside";

/// Everything but the times of what was said elsewhere, which nobody knows.
fn lines(lab: &mut Lab) -> Vec<String> {
    let rows = lab.rows();
    let rows = rows.iter().filter_map(|row| row.split_once(' '));
    let line = |(_, row): (&str, &str)| match row.split_once(' ') {
        Some((when, line)) if when.starts_with('@') => line.to_owned(),
        _ => row.to_owned(),
    };
    rows.map(line).collect()
}

/// The ids of the rows but for what only this engine says.
fn ids(lab: &mut Lab) -> Vec<String> {
    let rows = lab.rows();
    let rows = rows.iter().filter(|row| !row.ends_with(NOTICE));
    rows.map(|row| row.split(' ').next().expect("an id").to_owned())
        .collect()
}

/// The program is gone before it reads ours: the very words, said there before that, are not it.
#[test]
fn the_same_words_said_elsewhere_before_do_not_stand_for_ours() {
    for is_same_engine in [true, false] {
        let mut lab = Lab::new();
        lab.turn("First.", "One.");
        lab.agy.is_written_beside("Go on.", "Two.");
        lab.is_given_nothing();
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        lab.talk.send("Go on.").expect("taken");
        let mut lab = if is_same_engine {
            lab.talk.fact(AgyFact::RelayLost);
            lab.reopened()
        } else {
            lab.killed()
        };
        assert_eq!(lab.agy.asked(), ["First.", "Go on.", "Go on."]);
        lab.reply("Three.");
        let after = ["said Two.", "end unknown 0", "> Go on.", "said Three."];
        let lines = lines(&mut lab);
        assert_eq!(lines[lines.len() - 5..lines.len() - 1], after);
    }
}

/// The very words that were said there are said here, before anybody knows of those.
#[test]
fn the_same_words_said_elsewhere_are_not_taken_for_ours() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.is_written_beside("Go on.", "Two.");
    lab.talk.send("Go on.").expect("taken");
    lab.is_given_nothing();
    assert_eq!(lab.talk.viewer.queue, [], "it stands in the conversation");
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["First.", "Go on.", "Go on."]);
    lab.reply("Three.");
    let expected = [
        "> First.",
        "said One.",
        "end done 10",
        NOTICE,
        "> Go on.",
        "said Two.",
        "end unknown 0",
        "> Go on.",
        "said Three.",
        "end done 10",
    ];
    assert_eq!(lines(&mut lab), expected);
    assert_eq!(lab.talk.viewer.queue, []);
    // The same for whoever takes it up; the notice is of its moment.
    let before = ids(&mut lab);
    let mut lab = lab.taken_up();
    let expected: Vec<&str> = expected.into_iter().filter(|row| *row != NOTICE).collect();
    assert_eq!(lines(&mut lab), expected);
    assert_eq!(ids(&mut lab), before);
    assert_eq!(lab.agy.asked().len(), 3);
}

/// The app is gone before another program ran.
#[test]
fn the_next_engine_sends_it_too_and_once() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.is_written_beside("Go on.", "Two.");
    lab.talk.send("Go on.").expect("taken");
    lab.is_given_nothing();
    let waiting = lab.talk.engine.waiting();
    let waiting: Vec<_> = waiting
        .iter()
        .map(|one| (one.message.text.as_str(), one.is_handed, one.in_vain))
        .collect();
    assert_eq!(waiting, [("Go on.", false, 0)]);
    let mut lab = lab.with(agy_support::Talk::taken_up);
    assert_eq!(lab.agy.asked(), ["First.", "Go on.", "Go on."]);
    lab.reply("Three.");
    let expected = [
        "> First.",
        "said One.",
        "end done 10",
        "> Go on.",
        "said Two.",
        "end unknown 0",
        "> Go on.",
        "said Three.",
        "end done 10",
    ];
    assert_eq!(lines(&mut lab), expected);
    let before = ids(&mut lab);
    let mut lab = lab.taken_up();
    assert_eq!(
        (lines(&mut lab), ids(&mut lab)),
        (expected.map(str::to_owned).to_vec(), before)
    );
}

/// A program that takes nothing is no program that broke: the message is not given up for it.
#[test]
fn however_often_that_happens_it_goes() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.talk.send("Mine.").expect("taken");
    for count in 0..5 {
        lab.agy
            .is_written_beside(&format!("There {count}."), "Yes.");
        lab.is_given_nothing();
        lab.talk.fact(AgyFact::RelayOpened);
        if count < 4 {
            // As far as the message, which is not taken either.
            lab.agy.opens(&mut lab.talk);
        }
    }
    lab.agy.serve(&mut lab.talk);
    lab.reply("Yours.");
    assert_eq!(lab.talk.viewer.queue, []);
    let lines = lines(&mut lab);
    assert_eq!(
        lines[lines.len() - 3..],
        ["> Mine.", "said Yours.", "end done 10"]
    );
    let ours = lines.iter().filter(|line| *line == "> Mine.");
    assert_eq!(ours.count(), 1, "{lines:#?}");
    let there = lines.iter().filter(|line| line.starts_with("> There"));
    assert_eq!(there.count(), 5, "{lines:#?}");
}

/// Nobody had read it as the person stopped: it goes along with what they say next.
#[test]
fn the_apps_own_message_that_was_stopped_goes_with_the_persons_next() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.is_written_beside("There.", "Two.");
    lab.talk
        .next_step("news", "A sub-session is done.", Vec::new())
        .expect("taken");
    lab.is_given_nothing();
    lab.talk.stop().expect("a stop");
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["First.", "There."]);
    lab.talk.send("Mine.").expect("taken");
    for _ in 0..2 {
        lab.agy.serve(&mut lab.talk);
        if lab.agy.is_running() {
            lab.reply("Yes.");
        }
    }
    let asked = lab.agy.asked().join("\n\n");
    let news = asked.matches("A sub-session is done.");
    assert_eq!(news.count(), 1, "{asked}");
    assert_eq!(lab.talk.viewer.queue, []);
}

/// The person stopped it here before the model said a word, and says it once more there.
#[test]
fn the_same_words_right_behind_a_stopped_message_are_shown() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.dies();
    // One that no program read had another place: they cannot be told apart by counting.
    lab.talk.send("Go on.").expect("taken");
    lab.talk.take_sent();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    lab.agy.is_written_beside("Go on.", "Two.");
    lab.talk.send("Mine.").expect("taken");
    lab.is_given_nothing();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    lab.reply("Yours.");
    let all = lines(&mut lab);
    let said: Vec<&String> = all.iter().filter(|row| row.starts_with("> ")).collect();
    assert_eq!(said, ["> First.", "> Go on.", "> Go on.", "> Mine."]);
}

/// It went into a turn, which did not take it, and once more behind that. The same words, said
/// elsewhere later on, are others.
#[test]
fn a_message_that_went_twice_takes_no_words_said_elsewhere() {
    let turned_down = |mut lab: Lab| {
        lab.agy.calls(&mut lab.talk, "make", true);
        // The person is asked just as it comes.
        lab.agy.serve(&mut lab.talk);
        lab.talk.answers("allow", None);
        lab.agy.serve(&mut lab.talk);
        lab.agy.is_done(&mut lab.talk, "fine");
        lab.reply("Zero.");
        lab
    };
    let never_read = |mut lab: Lab| {
        lab.agy.calls(&mut lab.talk, "make", false);
        lab.talk.stop().expect("a stop");
        lab.talk.take_sent();
        lab.taken_up()
    };
    let ways: [&dyn Fn(Lab) -> Lab; 2] = [&turned_down, &never_read];
    let said = |lab: &mut Lab| -> Vec<String> {
        let all = lines(lab).into_iter();
        all.filter(|row| row.starts_with("> ")).collect()
    };
    for way in ways {
        let mut lab = Lab::new();
        lab.send("First.");
        let taken = lab.talk.next_step("step", "Go on.", Vec::new());
        taken.expect("taken");
        let mut lab = way(lab);
        assert_eq!(lab.agy.asked(), ["First.", "Go on."]);
        lab.reply("One.");
        lab.agy.is_written_beside("Go on.", "Two.");
        lab.talk.send("Mine.").expect("taken");
        lab.is_given_nothing();
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        lab.reply("Three.");
        let expected = ["> First.", "> Go on.", "> Go on.", "> Mine."];
        assert_eq!(said(&mut lab), expected);
        assert_eq!(said(&mut lab.taken_up()), expected);
    }
}

/// Somebody only looked at it there: the message stays where it stands.
#[test]
fn where_nothing_was_said_nothing_moves() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.talk.send("Second.").expect("taken");
    lab.is_given_nothing();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    lab.reply("Two.");
    let expected = [
        "> First.",
        "said One.",
        "end done 10",
        "> Second.",
        "said Two.",
        "end done 10",
    ];
    assert_eq!(lines(&mut lab), expected);
    let mut lab = lab.taken_up();
    assert_eq!(lines(&mut lab), expected);
    assert_eq!(lab.agy.asked(), ["First.", "Second."]);
}

/// No message was on its way, as where another mode was chosen.
#[test]
fn what_was_said_elsewhere_is_shown_without_a_message_too() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    lab.agy.is_written_beside("There.", "Two.");
    lab.talk.set_mode("plan").expect("a choice");
    lab.is_given_nothing();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    let expected = [NOTICE, "> There.", "said Two.", "end unknown 0"];
    assert_eq!(lines(&mut lab)[3..], expected);
    assert_eq!(lab.talk.session(), SESSION);
    // It is told once, and nothing of it goes anywhere.
    let mut lab = lab.reopened();
    assert_eq!(lines(&mut lab)[3..], expected);
    assert_eq!(lab.agy.asked(), ["First.", "There."]);
}

/// Stopped by the person before anybody knew: it goes no more, and keeps its words, and those
/// that were said elsewhere stay another's.
#[test]
fn a_message_that_was_stopped_stays_so() {
    for (words, images) in [("Go on.", 0), ("", 1)] {
        let mut lab = Lab::new();
        lab.turn("First.", "One.");
        lab.agy.is_written_beside("Go on.", "Two.");
        let images = (0..images).map(|_| image("img-1")).collect();
        lab.talk.send_as("mine", words, images).expect("taken");
        lab.talk.advance(1_500);
        lab.talk.stop().expect("a stop");
        lab.is_given_nothing();
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        let mine = if words.is_empty() {
            "> [image]"
        } else {
            "> Go on."
        };
        let all = lines(&mut lab);
        assert_eq!(all[3], mine);
        let after = [NOTICE, "> Go on.", "said Two.", "end unknown 0"];
        assert_eq!(all[all.len() - 4..], after);
        assert_eq!(lab.agy.asked(), ["First.", "Go on."]);
        let mut lab = lab.taken_up();
        let again: Vec<String> = all.into_iter().filter(|row| row != NOTICE).collect();
        assert_eq!(lines(&mut lab), again);
        assert_eq!(lab.agy.asked(), ["First.", "Go on."]);
    }
}

/// Stopped after that, while no program ran.
#[test]
fn a_stop_before_the_next_program_holds() {
    for is_beside in [false, true] {
        let mut lab = Lab::new();
        lab.turn("First.", "One.");
        if is_beside {
            lab.agy.is_written_beside("There.", "Two.");
        }
        lab.talk.send("Mine.").expect("taken");
        lab.is_given_nothing();
        lab.talk.stop().expect("a stop");
        lab.talk.fact(AgyFact::RelayOpened);
        lab.agy.serve(&mut lab.talk);
        assert!(!lab.agy.asked().contains(&"Mine."));
        let shown = lines(&mut lab)
            .iter()
            .filter(|row| *row == "> Mine.")
            .count();
        assert_eq!(
            (shown, lab.talk.viewer.queue.len()),
            if is_beside { (0, 1) } else { (1, 0) }
        );
        if !is_beside {
            let before = lines(&mut lab);
            let mut lab = lab.taken_up();
            assert_eq!(lines(&mut lab), before);
        }
    }
}

/// More was said there than memory holds: the past has all of it.
#[test]
fn however_much_was_said_there_all_of_it_can_be_read() {
    let mut lab = Lab::new();
    lab.turn("First.", "One.");
    for count in 0..1_500 {
        lab.agy
            .is_written_beside(&format!("There {count}."), "Yes.");
    }
    lab.talk.send("Mine.").expect("taken");
    lab.is_given_nothing();
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    lab.reply("Yours.");
    let all = lines(&mut lab);
    let there: Vec<&String> = all
        .iter()
        .filter(|row| row.starts_with("> There"))
        .collect();
    let expected: Vec<String> = (0..1_500)
        .map(|count| format!("> There {count}."))
        .collect();
    assert_eq!(there, expected.iter().collect::<Vec<_>>());
    assert_eq!(all[..3], ["> First.", "said One.", "end done 10"]);
    assert_eq!(
        all[all.len() - 3..],
        ["> Mine.", "said Yours.", "end done 10"]
    );
}
