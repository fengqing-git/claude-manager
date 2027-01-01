//! What goes on behind a conversation: `agy` answers no message while a command of it does, for
//! hours if need be, and has the model called on again when one is over.

mod agy_support;

use agy_support::{Lab, Player, Sample, Talk, image, line_of};
use cm_chat::agy::AgyFact;
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::{ChatItem, ConversationState};
use pretty_assertions::assert_eq;
use serde_json::json;

/// Long enough for whatever is over by silence.
const QUIET: i64 = 2_000;

fn is_stopped(lab: &Lab) -> bool {
    lab.talk.last("session/cancel").is_some()
}

fn picture(lab: &mut Lab) -> Vec<String> {
    lab.talk.picture()
}

/// The person's message `words`, one way or the other.
fn say(lab: &mut Lab, way: &str, words: &str) {
    let taken = match way {
        "queue" => lab.talk.send(words),
        "step" => lab.talk.next_step("step", words, Vec::new()),
        _ => lab.talk.send_now(words),
    };
    taken.expect("taken");
}

const WAYS: [(PersonMessages, &str); 4] = [
    (PersonMessages::AfterTurn, "queue"),
    (PersonMessages::AfterTurn, "step"),
    (PersonMessages::AfterTurn, "now"),
    (PersonMessages::AtOnce, "queue"),
];

#[test]
fn a_message_goes_while_a_server_runs_and_ends_nothing() {
    for (person, way) in WAYS {
        let mut lab = Lab::of(person);
        lab.starts("server", false);
        assert_eq!(lab.talk.state(), ConversationState::Replying, "{way}");
        lab.talk.advance(QUIET);
        let expected = [
            "> Start it.",
            "said I start it.",
            "Bash server: running",
            "said It runs.",
            "end done 20",
            "-- idle",
        ];
        let before = picture(&mut lab);
        assert_eq!(before.len(), expected.len(), "{before:#?}");
        assert_eq!(
            (&before[4], &before[5]),
            (&expected[4].to_owned(), &expected[5].to_owned())
        );
        assert_eq!(lab.talk.engine.background_count(), 1);
        say(&mut lab, way, "Next message.");
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.talk.state(), ConversationState::Replying);
        lab.reply("Here.");
        lab.talk.advance(QUIET);
        let after = picture(&mut lab);
        assert_eq!(
            after[5..],
            ["> Next message.", "said Here.", "end done 10", "-- idle"]
        );
        assert_eq!(after[..5], before[..5]);
        assert!(!is_stopped(&lab), "{way}");
        assert_eq!(
            (lab.agy.behind(), lab.talk.engine.background_count()),
            (1, 1)
        );
        // The same for whoever takes it up; only the server ended with its program.
        let rows = lab.rows();
        let mut lab = lab.taken_up();
        let after = lab.rows();
        assert_eq!((rows.len(), &rows[3..]), (after.len(), &after[3..]));
        assert_eq!(lab.talk.engine.background_count(), 0);
    }
}

/// Nobody waits for the silence who does not have to.
#[test]
fn a_message_that_is_to_be_read_now_waits_for_nothing() {
    for (person, way) in WAYS {
        let mut lab = Lab::of(person);
        lab.starts("server", false);
        say(&mut lab, way, "Next message.");
        lab.agy.serve(&mut lab.talk);
        let is_now = way == "now";
        assert_eq!(lab.agy.asked().len(), if is_now { 2 } else { 1 }, "{way}");
        lab.talk.advance(QUIET);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.agy.asked(), ["Start it.", "Next message."]);
        lab.reply("Here.");
        assert!(!is_stopped(&lab));
        assert_eq!(lab.agy.behind(), 1);
    }
}

#[test]
fn the_model_says_what_came_of_a_command_by_itself() {
    let mut lab = Lab::new();
    lab.starts("make", false);
    lab.talk.advance(600_000);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    lab.agy.behind_is_done(&mut lab.talk, 0, "made");
    assert_eq!(lab.talk.engine.background_count(), 0);
    lab.agy.says(&mut lab.talk, "It is made.");
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.agy.count(&mut lab.talk);
    // The answer to the message ends this one, and not the first once more.
    lab.agy.ends(&mut lab.talk);
    let expected = [
        "> Start it.",
        "said I start it.",
        "Bash make: done made",
        "said It runs.",
        "end done 20",
        "said It is made.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(picture(&mut lab), expected);
    lab.turn("Next.", "Here.");
    let after = ["> Next.", "said Here.", "end done 10", "-- idle"];
    assert_eq!(picture(&mut lab)[7..], after);
    let rows = lab.rows();
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), rows);
    let mut lab = lab.taken_up();
    assert_eq!(lab.rows(), rows);
}

/// Two servers: the model speaks up for the one that ended, and `agy` still has not answered.
#[test]
fn the_model_works_by_itself_and_nobody_says_that_it_is_done() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    lab.send("And make it.");
    lab.agy.calls(&mut lab.talk, "make", false);
    lab.agy.goes_behind(false);
    lab.reply("I do.");
    lab.talk.advance(QUIET);
    lab.agy.behind_is_done(&mut lab.talk, 1, "made");
    // It begins with a tool this time, and the count comes ahead of the words.
    lab.agy.calls(&mut lab.talk, "ls", false);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.agy.is_done(&mut lab.talk, "one file");
    lab.agy.count(&mut lab.talk);
    lab.agy.says(&mut lab.talk, "Made.");
    lab.agy.ends(&mut lab.talk);
    lab.talk.advance(QUIET);
    let after = [
        "Bash ls: done one file",
        "said Made.",
        "end done 20",
        "-- idle",
    ];
    let all = picture(&mut lab);
    assert_eq!(all[all.len() - 4..], after);
    assert_eq!(lab.talk.engine.background_count(), 1);
    assert!(!is_stopped(&lab));
}

/// The count of an answer now and then comes just ahead of it, while nothing runs yet.
#[test]
fn a_count_ahead_of_the_words_that_begin_a_turn_is_theirs() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    lab.agy.is_woken();
    lab.agy.count(&mut lab.talk);
    lab.agy.says(&mut lab.talk, "A thought of mine.");
    lab.agy.ends(&mut lab.talk);
    lab.talk.advance(QUIET);
    let all = picture(&mut lab);
    assert_eq!(
        all[5..],
        ["said A thought of mine.", "end done 10", "-- idle"]
    );
}

/// The message went off as the model began to speak by itself: what it says is of that.
#[test]
fn a_message_that_crosses_the_models_own_words_stands_behind_them() {
    for has_end in [true, false] {
        let mut lab = Lab::new();
        lab.starts("make", false);
        lab.talk.advance(QUIET);
        lab.talk.send("Next.").expect("taken");
        let queue = &lab.talk.viewer.queue;
        assert_eq!(queue.len(), 1, "nobody read it yet");
        lab.agy.behind_is_done(&mut lab.talk, 0, "made");
        lab.says("It is made.");
        if has_end {
            lab.agy.ends(&mut lab.talk);
        }
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.talk.viewer.queue, []);
        lab.reply("Here.");
        let after = [
            "said It is made.",
            "end done 10",
            "> Next.",
            "said Here.",
            "end done 10",
            "-- idle",
        ];
        assert_eq!(picture(&mut lab)[5..], after, "{has_end}");
        assert_eq!(lab.agy.asked(), ["Start it.", "Next."]);
        let rows = lab.rows();
        let mut lab = lab.taken_up();
        assert_eq!(lab.rows(), rows);
    }
}

/// No turn runs: the stop is of the command alone, and `agy` is told all the same.
#[test]
fn a_stop_ends_what_goes_on_behind() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    assert!(!is_stopped(&lab));
    lab.talk.stop().expect("a stop");
    assert!(is_stopped(&lab));
    // `agy` turns down what comes before it is done with the stop.
    lab.talk.send("Next.").expect("taken");
    assert_eq!(lab.talk.prompts(), ["Start it."]);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Start it.", "Next."]);
    lab.reply("Here.");
    let all = picture(&mut lab);
    assert_eq!(all[2], "Bash server: stopped");
    assert_eq!(
        all[5..],
        ["> Next.", "said Here.", "end done 10", "-- idle"]
    );
    assert_eq!(lab.talk.engine.background_count(), 0);
    assert!(!lab.talk.engine.is_ended());
}

/// A job for every hour: `agy` answers the message at once, and nothing says when the model is
/// done with a firing, nor that it was stopped.
#[test]
fn what_no_message_asked_for_ends_by_itself() {
    let mut lab = Lab::new();
    lab.starts("job", true);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    lab.agy.is_woken();
    lab.says("I look.");
    lab.run("ls");
    lab.says("All is well.");
    lab.agy.ends(&mut lab.talk);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.talk.advance(QUIET);
    let after = [
        "said I look.",
        "Bash ls: done fine",
        "said All is well.",
        "end done 0",
        "-- idle",
    ];
    assert_eq!(picture(&mut lab)[5..], after);
    // Stopped in the midst of the next one.
    lab.agy.is_woken();
    lab.says("I look again.");
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(QUIET);
    let after = [
        "said I look again.",
        "notice turn_stopped",
        "end stopped 0",
        "-- idle",
    ];
    assert_eq!(picture(&mut lab)[9..], after);
    lab.turn("Next.", "Here.");
    assert!(!lab.talk.engine.is_ended());
    // One that fails is over too.
    lab.starts("job", true);
    lab.agy.is_woken();
    lab.agy
        .fails(&mut lab.talk, "the moon is in the way", false);
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Failed);
}

#[test]
fn a_no_while_a_server_runs_ends_the_turn() {
    for why in [None, Some("Not that one.")] {
        let mut lab = Lab::new();
        lab.starts("server", false);
        lab.talk.advance(QUIET);
        lab.send("Clean up.");
        lab.agy.calls(&mut lab.talk, "rm -r old", true);
        lab.talk.answers("deny", why);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.talk.state(), ConversationState::Replying);
        lab.talk.advance(QUIET);
        lab.agy.serve(&mut lab.talk);
        let has_notice = picture(&mut lab).contains(&"notice turn_stopped_by_denial".to_owned());
        assert_eq!(has_notice, why.is_none());
        assert_eq!(lab.agy.asked().len(), 2 + why.iter().count());
        assert!(!is_stopped(&lab));
        assert_eq!(lab.agy.behind(), 1);
    }
}

/// Its row left memory long ago, and what came of it goes where it stands.
#[test]
fn a_command_that_ends_much_later_stands_there_once() {
    // How much was done before it, while it ran, and after it.
    for (before, meanwhile, after) in [(2, 1_300, 5), (120, 930, 700)] {
        let mut lab = Lab::new();
        lab.send("Go.");
        for count in 0..before {
            lab.agy.says(&mut lab.talk, &format!("B{count}."));
            lab.run(&format!("early {count}"));
        }
        lab.agy.says(&mut lab.talk, "Now.");
        lab.agy.calls(&mut lab.talk, "server", false);
        lab.agy.goes_behind(false);
        for count in 0..meanwhile {
            lab.agy.says(&mut lab.talk, &format!("W{count}."));
            lab.run(&format!("make {count}"));
        }
        lab.agy.behind_is_done(&mut lab.talk, 0, "over");
        for count in 0..after {
            lab.agy.says(&mut lab.talk, &format!("L{count}."));
            lab.run(&format!("late {count}"));
        }
        lab.reply("The end.");
        stands_once(&mut lab, "Bash server: done over");
        let rows = lab.rows();
        let mut lab = lab.taken_up();
        assert_eq!(lab.rows(), rows);
    }
}

fn stands_once(lab: &mut Lab, row: &str) {
    let all = lab.talk.everything();
    let mut ids: Vec<&str> = all.iter().map(|item| item.id.as_str()).collect();
    ids.sort_unstable();
    let count = ids.len();
    ids.dedup();
    assert_eq!(ids.len(), count, "nothing stands there twice");
    let is_it = |item: &&ChatItem| line_of(item).starts_with("Bash server:");
    let rows: Vec<String> = all.iter().filter(is_it).map(line_of).collect();
    assert_eq!(rows, [row]);
}

#[test]
fn a_server_that_ends_with_its_program_stands_there_once() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    for count in 0..700 {
        lab.send(&format!("m{count}"));
        lab.run("make");
        lab.reply("Made.");
        lab.talk.advance(QUIET);
    }
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayExited);
    stands_once(&mut lab, "Bash server: stopped");
}

/// No program runs for a while, and another one is started later.
#[test]
fn between_two_programs_a_message_waits_and_nothing_goes_on() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayLost);
    assert_eq!(lab.talk.engine.background_count(), 0);
    assert_eq!(picture(&mut lab)[2], "Bash server: stopped");
    lab.talk.send("Next.").expect("taken");
    lab.talk.stop().expect("nothing to stop");
    lab.talk.advance(60_000);
    assert_eq!(lab.talk.prompts(), ["Start it."]);
    assert!(!lab.talk.engine.is_ended());
    lab.talk.fact(AgyFact::RelayOpened);
    lab.agy.serve(&mut lab.talk);
    lab.reply("Here.");
    let after = ["> Next.", "said Here.", "end done 10", "-- idle"];
    assert_eq!(picture(&mut lab)[5..], after);
    // In the midst of a turn that is over with its program.
    lab.send("Work.");
    lab.agy.says(&mut lab.talk, "Half");
    lab.agy.dies();
    lab.talk.fact(AgyFact::RelayLost);
    let all = picture(&mut lab);
    let after = [
        "said Half",
        "notice turn_interrupted",
        "end stopped 0",
        "-- idle",
    ];
    assert_eq!(all[all.len() - 4..], after);
}

/// A picture in a message behind an unanswered one: `agy` turns it down, and goes on as it was.
#[test]
fn a_bad_picture_behind_a_server_waits_for_the_person() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    let taken = lab.talk.send_as("look", "Look.", vec![image("img-1")]);
    taken.expect("taken");
    lab.talk.advance(QUIET);
    let ask = lab.talk.take_sent().pop().expect("a message");
    let why = "Invalid prompt: prompt[1]: image: invalid image/png payload";
    lab.talk.refuse(&ask["id"], -32602, why);
    let after = [
        "notice image_failed image=1 images=1 reason=format",
        "queued Look. failed",
        "-- idle",
    ];
    assert_eq!(picture(&mut lab)[5..], after);
    assert!(!is_stopped(&lab));
}

fn sends_off(talk: &mut Talk, id: &str) {
    let args = json!({ "Role": "Helper", "TypeName": "self", "Prompt": "Look." });
    talk.call(id, "invoke_subagent", &args, "in_progress");
    talk.call(id, "invoke_subagent", &args, "completed");
}

/// `agy` says no word of a subagent, neither while it works nor when it is done.
#[test]
fn while_a_subagent_works_the_conversation_does() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.send("Send one off.");
    sends_off(&mut lab.talk, "sub-1");
    lab.says("It works.");
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    // The model has nothing to do, and reads a message at once.
    lab.talk.send("And this.").expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.says("That too.");
    lab.talk.advance(300_000);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    assert!(!is_stopped(&lab));
    lab.reply("It found it.");
    let after = [
        "said It works.",
        "> And this.",
        "said That too.",
        "said It found it.",
        "end done 30",
        "-- idle",
    ];
    assert_eq!(picture(&mut lab)[2..], after);
}

/// With a server beside them `agy` never says that the turn is over.
#[test]
fn a_subagent_beside_a_server_keeps_nothing_for_ever() {
    let begin = || {
        let mut lab = Lab::new();
        lab.send("Go.");
        lab.agy.calls(&mut lab.talk, "server", false);
        lab.agy.goes_behind(false);
        sends_off(&mut lab.talk, "sub-1");
        lab.reply("Both run.");
        lab.talk.advance(QUIET);
        assert_eq!(lab.talk.state(), ConversationState::Replying);
        lab
    };
    // The model speaks up when it is done.
    let mut lab = begin();
    lab.agy.is_woken();
    lab.reply("It found it.");
    lab.talk.advance(QUIET);
    let all = picture(&mut lab);
    assert_eq!(
        all[all.len() - 3..],
        ["said It found it.", "end done 30", "-- idle"]
    );
    // It was read with a tool's result, and nobody said so.
    let mut lab = begin();
    lab.talk.advance(660_000);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    // A message waits for neither.
    let mut lab = begin();
    lab.talk.send("Next.").expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.reply("Here.");
    assert_eq!(lab.agy.asked(), ["Go.", "Next."]);
    assert!(!is_stopped(&lab));
}

/// A tool that is long over is told once more now and then: the model does nothing for that.
#[test]
fn what_is_said_once_more_beside_a_server_begins_nothing() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.agy.says_late(&mut lab.talk);
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    lab.send("Go.");
    lab.run("make");
    lab.reply("Made.");
    lab.agy.says_late(&mut lab.talk);
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// The message came just as a job had its hour, and that failed: `agy` never answers it.
#[test]
fn an_error_that_no_end_follows_is_stopped_beside_a_job_too() {
    let mut lab = Lab::new();
    lab.starts("job", true);
    lab.talk.advance(QUIET);
    lab.agy.is_woken();
    lab.send("Two.");
    let error = "the moon is in the way";
    lab.agy.fails(&mut lab.talk, error, true);
    lab.talk.advance(15_000);
    lab.agy.serve(&mut lab.talk);
    assert!(is_stopped(&lab));
    lab.turn("Three.", "Here.");
    let all = picture(&mut lab);
    let expected = ["> Three.", "said Here.", "end done 10", "-- idle"];
    assert_eq!(all[all.len() - 4..], expected);
    assert_eq!(lab.agy.asked(), ["Start it.", "Two.", "Three."]);
}

/// Its request failed, and then a command ends that it hears of: that is a turn of its own, also
/// as the conversation is read again.
#[test]
fn a_command_that_ends_behind_an_error_has_the_model_called_on_anew() {
    for wait in [0, QUIET] {
        let mut lab = Lab::new();
        lab.starts("server", true);
        lab.talk.advance(QUIET);
        lab.agy.is_woken();
        lab.agy.says(&mut lab.talk, "It still runs.");
        let error = "the moon is in the way";
        lab.agy.fails(&mut lab.talk, error, false);
        lab.agy.behind_is_done(&mut lab.talk, 0, "bye");
        lab.talk.advance(wait);
        lab.agy.says(&mut lab.talk, "It is over.");
        assert_eq!(lab.talk.state(), ConversationState::Replying, "{wait}");
        lab.agy.count(&mut lab.talk);
        lab.agy.ends(&mut lab.talk);
        lab.talk.advance(QUIET);
        assert_eq!(lab.talk.state(), ConversationState::Idle, "{wait}");
        let rows = lab.rows();
        let ends = rows.iter().filter(|row| row.starts_with("end-"));
        assert_eq!(ends.count(), 3, "{rows:#?}");
        let mut lab = lab.taken_up();
        assert_eq!(lab.rows(), rows, "{wait}");
    }
}

/// The count of its next answer comes ahead of what is in that: a message that waits does not go
/// in between, as `agy` has it behind the answer.
#[test]
fn what_waits_goes_behind_what_the_model_was_called_on_for_before() {
    let mut lab = Lab::new();
    lab.starts("server", true);
    lab.talk.advance(QUIET);
    lab.agy.is_woken();
    lab.agy.says(&mut lab.talk, "It still runs.");
    lab.talk.send("Two.").expect("taken");
    let error = "the moon is in the way";
    lab.agy.fails(&mut lab.talk, error, false);
    lab.talk.advance(1_000);
    lab.agy.is_woken();
    lab.run("make");
    lab.says("Made.");
    lab.agy.ends(&mut lab.talk);
    lab.talk.advance(QUIET);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Start it.", "Two."]);
    lab.reply("Yes.");
    let all = picture(&mut lab);
    let expected = [
        "Bash make: done fine",
        "said Made.",
        // `agy` says of no such turn what it took.
        "end done 0",
        "> Two.",
        "said Yes.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(all[all.len() - expected.len()..], expected);
    // The server ends with its program.
    let lasting = |lab: &mut Lab| {
        let mut rows = lab.rows();
        rows.retain(|row| !row.contains("Bash server"));
        rows
    };
    let rows = lasting(&mut lab);
    let mut lab = lab.taken_up();
    assert_eq!(lasting(&mut lab), rows);
}

/// The model went on without a command, and all it says is that its request failed.
#[test]
fn an_error_is_no_answer_though_a_command_ends_with_the_stop() {
    let mut lab = Lab::new();
    lab.send("Go.");
    lab.agy.calls(&mut lab.talk, "server", false);
    let taken = lab.talk.next_step("joins", "And hurry.", Vec::new());
    taken.expect("taken");
    lab.agy.serve(&mut lab.talk);
    lab.agy.goes_behind(false);
    lab.agy.fails(&mut lab.talk, "the moon is in the way", true);
    lab.talk.advance(15_000);
    lab.agy.serve(&mut lab.talk);
    assert!(is_stopped(&lab));
    let rows = lab.rows();
    assert!(!rows.iter().any(|row| row.contains("said ⚠")), "{rows:#?}");
    assert!(
        rows.iter().any(|row| row.contains("turn_error")),
        "{rows:#?}"
    );
    let mut lab = lab.taken_up();
    let after = lab.rows();
    assert_eq!(after[..rows.len()], rows);
}

/// Nobody hears its count: the person's stop comes first.
#[test]
fn an_answer_stays_where_the_end_of_a_command_brings_another() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.turn("Two.", "It still runs.");
    lab.agy.behind_is_done(&mut lab.talk, 0, "bye");
    lab.agy.says(&mut lab.talk, "It is over.");
    lab.talk.stop().expect("a stop");
    lab.agy.serve(&mut lab.talk);
    let all = picture(&mut lab);
    let said = all.iter().filter(|row| row.starts_with("said "));
    let said: Vec<&String> = said.collect();
    assert_eq!(
        said[1..],
        ["said It runs.", "said It still runs.", "said It is over."]
    );
}

/// The count of the answer that made the call came ahead of it, with no turn there yet.
#[test]
fn words_whose_count_is_yet_to_come_are_waited_for() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    lab.agy.is_woken();
    lab.agy.calls(&mut lab.talk, "another", false);
    lab.agy.goes_behind(false);
    lab.agy.says(&mut lab.talk, "Half of");
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.reply(" it.");
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// Its command is heard of, as the person was asked about that.
/// The person stops what goes on behind just as the model is called on for it.
#[test]
fn words_that_cross_a_stop_are_a_turn_of_their_own() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    lab.agy.is_woken();
    lab.talk.stop().expect("a stop");
    lab.agy.says(&mut lab.talk, "It says");
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(QUIET);
    let after = picture(&mut lab);
    let expected = [
        "end done 20",
        "said It says",
        "notice turn_stopped",
        "end stopped 0",
        "-- idle",
    ];
    assert_eq!(after[4..], expected);
    let mut lab = lab.taken_up();
    assert_eq!(picture(&mut lab)[4..], expected);
}

/// The model thinks for long over what a tool gave it. That it said something before is no sign
/// that it is done.
#[test]
fn a_model_that_thinks_behind_a_tool_is_not_done_where_nobody_counts() {
    let mut lab = Lab::new();
    lab.send("Go.");
    lab.talk.says(2, "I start it.");
    let server = json!({ "CommandLine": "server" });
    lab.talk
        .call("call-1", "run_command", &server, "in_progress");
    lab.talk.says(4, "I look.");
    let look = json!({ "CommandLine": "ls" });
    lab.talk.call("call-2", "run_command", &look, "in_progress");
    lab.talk.ran("call-2", "ls", "one file");
    lab.talk.advance(120_000);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.talk.says(6, "There is one file.");
    lab.talk.advance(59_000);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.talk.advance(2_000);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// As the real one tells it where a subagent asks for its command while the model speaks.
#[test]
fn a_subagents_call_in_the_midst_of_an_answer_keeps_no_message() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.send("Send one off.");
    let args = json!({ "Role": "Helper", "TypeName": "self", "Prompt": "Look." });
    for status in ["in_progress", "completed"] {
        lab.talk.call("sub-1", "invoke_subagent", &args, status);
    }
    lab.agy.says(&mut lab.talk, "It works, ");
    let id = "00000000-0000-4000-8000-0000000000aa:call-1";
    for status in ["in_progress", "completed"] {
        let args = json!({ "CommandLine": "make" });
        lab.talk.call(id, "run_command", &args, status);
    }
    lab.agy.says(&mut lab.talk, "and I wait.");
    lab.agy.count(&mut lab.talk);
    lab.talk.advance(QUIET);
    lab.talk.send("And this.").expect("taken");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Send one off.", "And this."]);
    lab.talk.advance(15_000);
    assert!(!is_stopped(&lab));
}

/// The model may take its time over a message that it reads already: nothing is stopped for that,
/// least of all what its subagents do.
#[test]
fn a_model_that_thinks_about_a_message_is_not_stopped_for_it() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.send("Send one off.");
    sends_off(&mut lab.talk, "sub-1");
    lab.says("It works.");
    lab.talk.advance(QUIET);
    lab.talk.send("And this.").expect("taken");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Send one off.", "And this."]);
    lab.talk.advance(120_000);
    assert!(!is_stopped(&lab));
    lab.says("That too.");
    lab.talk.advance(QUIET);
    let after = picture(&mut lab);
    assert!(after.contains(&"> And this.".to_owned()), "{after:#?}");
    assert!(!is_stopped(&lab));
}

/// A subagent asks the service more often than any model would for nothing.
#[test]
fn what_subagents_ask_is_not_taken_for_empty_answers() {
    let mut lab = Lab::new();
    lab.send("Send one off.");
    let args = json!({ "Role": "Helper", "TypeName": "self", "Prompt": "Look." });
    for status in ["in_progress", "completed"] {
        lab.talk.call("sub-1", "invoke_subagent", &args, status);
    }
    lab.says("It works.");
    for count in 0..60 {
        let id = format!("00000000-0000-4000-8000-0000000000aa:call-{count}");
        let args = json!({ "CommandLine": "make" });
        lab.talk.call(&id, "run_command", &args, "in_progress");
        lab.agy.count(&mut lab.talk);
        lab.talk.call(&id, "run_command", &args, "completed");
    }
    assert!(!is_stopped(&lab));
}

#[test]
fn what_a_subagent_does_keeps_no_message() {
    let mut lab = Lab::of(PersonMessages::AtOnce);
    lab.send("Send one off.");
    sends_off(&mut lab.talk, "sub-1");
    lab.says("It works.");
    let id = "00000000-0000-4000-8000-0000000000aa:call-1";
    let args = json!({ "CommandLine": "make" });
    for status in ["in_progress", "completed"] {
        lab.talk.call(id, "run_command", &args, status);
    }
    lab.talk.advance(QUIET);
    lab.talk.send("And this.").expect("taken");
    lab.agy.serve(&mut lab.talk);
    assert_eq!(lab.agy.asked(), ["Send one off.", "And this."]);
    lab.says("That too.");
    lab.talk.advance(60_000);
    assert!(!is_stopped(&lab));
}

/// It may have nothing in it. The model may as well think for minutes, but not for ever.
#[test]
fn an_empty_answer_beside_a_server_is_waited_out() {
    let mut lab = Lab::new();
    lab.starts("server", false);
    lab.talk.advance(QUIET);
    lab.send("And?");
    lab.agy.count(&mut lab.talk);
    lab.agy.ends(&mut lab.talk);
    lab.talk.send("Next.").expect("taken");
    lab.talk.advance(500_000);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    assert_eq!(lab.agy.asked(), ["Start it.", "And?"]);
    lab.talk.advance(200_000);
    lab.agy.serve(&mut lab.talk);
    lab.reply("Here.");
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    assert_eq!(lab.agy.asked(), ["Start it.", "And?", "Next."]);
    assert!(!is_stopped(&lab));
}

/// What was recorded, with a silence before the client's messages and what says all of `late`.
fn played(name: &str, client: &str, late: &[&str]) -> Vec<String> {
    let player = Player::new(Sample::read(name).of(client));
    let mut talk = player.play_with_waits(|line| {
        let said = line.message.to_string();
        let is_message = line.is_ours && said.contains("session/prompt");
        is_message || (!line.is_ours && late.iter().all(|word| said.contains(word)))
    });
    assert!(!talk.engine.is_ended());
    let picture = talk.picture();
    let lines = picture.iter().map(|line| line.trim_end().to_owned());
    lines.collect()
}

#[test]
fn recorded_commands_and_a_timer_that_end_one_by_one() {
    let expected = [
        "> One.",
        "said I start it.",
        "Bash sleep 3; echo woke: done woke",
        "said It runs.",
        "Bash sleep 6; echo late: done late",
        "said Both run.",
        "end done 30",
        "said Both run.",
        "end done 10",
        "said Both run.",
        "end done 10",
        "> Two.",
        "said I set it.",
        "schedule : done",
        "said It is set.",
        "end done 20",
        "said I look.",
        "Bash echo looked: done looked",
        "said Looked.",
        "end done 20",
        "-- idle",
    ];
    let played = played("background", "a", &["completed", "Duration"]);
    assert_eq!(played, expected);
}

#[test]
fn a_recorded_message_while_a_command_goes_on() {
    let expected = [
        "> One.",
        "said I start it.",
        "Bash sleep 25; echo woke: done woke",
        "said It runs.",
        "end done 20",
        "> Three.",
        "said Third.",
        "end done 10",
        "said Third.",
        "end done 10",
        "-- idle",
    ];
    let played = played("background_next", "a", &["completed", "Duration"]);
    assert_eq!(played, expected);
}

/// A job for every minute: each time the model does something with no message, and says no end.
#[test]
fn a_recorded_timer_that_nobody_waits_for() {
    let begin = [
        "> One.",
        "said I set it.",
        "schedule : done",
        "said It is set.",
        "end done 20",
    ];
    // The person's message goes into it.
    let played_one = played("timer", "a", &["step-5"]);
    assert_eq!(played_one[..5], begin);
    let expected = [
        "said I look.",
        "Bash sleep 6; echo looked: done looked",
        "> Two.",
        "said Second answer.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(played_one[5..], expected);
    // The service fails.
    let played_one = played("timer_asks", "a", &["step-5"]);
    assert_eq!(played_one[..5], begin);
    let detail = "generating and executing: Error 400, Message: bad request";
    assert!(played_one[5].starts_with("notice turn_error"));
    assert!(played_one[5].contains(detail), "{}", played_one[5]);
    let expected = [
        "end error 0",
        "> Two.",
        "said Second.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(played_one[6..], expected);
    // It asks for leave, and the person says no.
    let played_one = played("timer_asks", "b", &["step-5"]);
    assert_eq!(played_one[..5], begin);
    let expected = [
        "said I look.",
        "Bash echo looked: stopped refused permission check failed for command \"echo looked\": user deni",
        "card deny",
        "notice turn_stopped_by_denial",
        "end stopped 0",
        "> Two.",
        "said Second.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(played_one[5..], expected);
}

#[test]
fn recorded_subagents_beside_a_server() {
    let expected = [
        "> One.",
        "said I ask.",
        "Agent Helper: done",
        "Agent Helper: done",
        "Bash sleep 300: done",
        "said They work.",
        "said They work.",
        "said They work.",
        "end done 40",
        "-- idle",
    ];
    assert_eq!(played("helpers", "a", &["1322"]), expected);
}
