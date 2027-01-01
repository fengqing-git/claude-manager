//! The subagents of a conversation: the panel lists what each did and whether it is at work, a card
//! says that one of them asks, and none is called by another's name.

mod agy_support;

use agy_support::{Lab, Line, Player, Sample};
use cm_chat::conversation::PersonMessages;
use cm_chat_proto::ConversationState;
use pretty_assertions::assert_eq;
use serde_json::json;

/// How long after the last word a turn is over that nobody says the end of.
const QUIET: i64 = 60_000;
/// How long one that nobody hears of may be at work.
const TEN_MINUTES: i64 = 600_000;

fn working() -> Lab {
    let mut lab = Lab::new();
    lab.send("Send some off.");
    lab
}

fn asker(lab: &Lab) -> Option<String> {
    let card = lab.talk.waiting_cards().first().cloned().expect("a card");
    lab.talk.asker(&card)
}

/// What a card says, and what the panel does, of one that nobody can be mistaken for.
#[test]
fn one_alone_has_its_name() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.says("She looks.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running"#]);
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    assert_eq!(asker(&lab).as_deref(), Some("Ada"));
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running, make Running"#]);
    lab.talk.answers("allow", None);
    lab.agy.serve(&mut lab.talk);
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running, make Done"#]);

    // What she sent off works for her.
    lab.agy.helper_sends_off(0);
    lab.agy.helper_calls(&mut lab.talk, 1, "test", true);
    assert_eq!(asker(&lab).as_deref(), Some(""));
    let listed = [r#""Ada" Running, make Done"#, r#""" Running, test Running"#];
    assert_eq!(lab.talk.subagents(), listed);
}

#[test]
fn nobody_goes_by_the_name_of_another() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.sends_off(&mut lab.talk, "Bob");
    lab.says("They look.");
    assert_eq!(
        lab.talk.subagents(),
        [r#""Ada" Running"#, r#""Bob" Running"#]
    );
    // It is Bob, which `agy` does not say.
    lab.agy.helper_calls(&mut lab.talk, 1, "make", true);
    assert_eq!(asker(&lab).as_deref(), Some(""));
    let listed = [
        r#""Ada / Bob" Running, make Running"#,
        r#""Ada / Bob" Running"#,
    ];
    assert_eq!(lab.talk.subagents(), listed);
    lab.talk.answers("allow", None);
    lab.agy.serve(&mut lab.talk);
    lab.agy.helper_call_is_done(&mut lab.talk, 1);
    lab.agy.helper_calls(&mut lab.talk, 0, "test", true);
    assert_eq!(asker(&lab).as_deref(), Some(""));
    let listed = [
        r#""Ada / Bob" Running, make Done"#,
        r#""Ada / Bob" Running, test Running"#,
    ];
    assert_eq!(lab.talk.subagents(), listed);
}

/// One was done before the next began: what it sent off may yet ask.
#[test]
fn one_that_was_done_may_be_heard_of() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.helper_sends_off(0);
    lab.says("She looks.");
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_is_done(&mut lab.talk, 0);
    lab.says("Now Bob.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done"#]);
    lab.agy.sends_off(&mut lab.talk, "Bob");
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    assert_eq!(asker(&lab).as_deref(), Some(""));
}

/// The model is called on as each is done, and nobody says which: with the last all are.
#[test]
fn they_are_done_when_the_model_heard_of_all() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.sends_off(&mut lab.talk, "Bob");
    lab.says("They look.");
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_is_done(&mut lab.talk, 0);
    lab.says("One is back.");
    assert_eq!(
        lab.talk.subagents(),
        [r#""Ada" Running"#, r#""Bob" Running"#]
    );
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_is_done(&mut lab.talk, 0);
    lab.says("Both are.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done"#, r#""Bob" Done"#]);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.agy.ends(&mut lab.talk);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// It is over with that, and `agy` calls on nobody: the turn is as well.
#[test]
fn one_that_is_refused_is_over() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.says("She looks.");
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    lab.talk.answers("deny", Some("Ask me first."));
    assert_eq!(lab.talk.subagents(), [r#""Ada" Stopped, make Stopped"#]);
    lab.agy.serve(&mut lab.talk);
    assert_eq!(
        lab.talk.subagents(),
        [r#""Ada" Stopped, make Stopped refused"#]
    );
    let said = lab.agy.asked();
    assert_eq!(said, ["Send some off.", "Ask me first."]);
}

/// A request of the model's that fails ends the turn at once, and nobody else's work.
const BAD: &str = "Error 400, Message: bad request, Status: INVALID_ARGUMENT, Details: []";

#[test]
fn they_go_on_where_the_model_failed() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.fails(&mut lab.talk, BAD, false);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running"#]);
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    assert_eq!(asker(&lab).as_deref(), Some("Ada"));
    assert_eq!(lab.talk.state(), ConversationState::NeedsApproval);
    lab.talk.answers("deny", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(2_000);
    assert_eq!(
        lab.talk.state(),
        ConversationState::Idle,
        "nobody is called on for it"
    );
    let listed = [r#""Ada" Stopped, make Stopped refused"#];
    assert_eq!(lab.talk.subagents(), listed);
}

/// Of one that was done just before the request failed nobody hears any more.
#[test]
fn one_that_nobody_hears_of_is_taken_to_be_done() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.fails(&mut lab.talk, BAD, false);
    let told = lab.talk.picture();
    let expected = ["end error 10", "-- replying"];
    assert_eq!(
        told[told.len() - 2..],
        expected,
        "the error is told at once"
    );
    lab.talk.advance(TEN_MINUTES - 1);
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running"#]);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    lab.talk.advance(1);
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done"#]);
    assert_eq!(lab.talk.next_timer(), None);
    assert_eq!(lab.talk.state(), ConversationState::Failed);
}

/// The model's request failed while Ada is at work: the turn is over, and she is not.
fn failed_beside_ada() -> Lab {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.helper_calls(&mut lab.talk, 0, "make", false);
    lab.agy.fails(&mut lab.talk, BAD, false);
    lab
}

/// The person turned down what the model itself wanted to do while Ada is at work.
fn refused_beside_ada() -> Lab {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.helper_calls(&mut lab.talk, 0, "make", false);
    lab.agy.calls(&mut lab.talk, "rm -r old", true);
    lab.talk.answers("deny", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(2_000);
    lab
}

/// The official one ends her at once, though no message is open, and takes the next one.
#[test]
fn a_stop_ends_one_that_no_turn_waits_for() {
    for mut lab in [failed_beside_ada(), refused_beside_ada()] {
        assert_eq!(lab.talk.subagents(), [r#""Ada" Running, make Running"#]);
        assert!(lab.talk.last("session/cancel").is_none());
        lab.talk.stop().expect("a stop");
        assert!(lab.talk.last("session/cancel").is_some());
        assert_eq!(lab.talk.subagents(), [r#""Ada" Stopped, make Stopped"#]);
        assert_eq!(lab.talk.engine.background_count(), 0);
        assert_ne!(lab.talk.state(), ConversationState::Replying);
        lab.agy.serve(&mut lab.talk);
        assert_eq!(lab.agy.helpers(), 0);
        assert_eq!(lab.talk.subagents(), [r#""Ada" Stopped, make Error"#]);
        lab.send("Go on.");
        assert_eq!(lab.agy.asked().last(), Some(&"Go on."));
        lab.reply("Yes.");
        assert_eq!(lab.talk.state(), ConversationState::Idle);
    }
}

/// Whoever ends programs that do nothing, or looks whether another one wrote in the conversation,
/// goes by these two: she writes in it herself.
#[test]
fn a_program_with_one_at_work_is_needed() {
    for mut lab in [failed_beside_ada(), refused_beside_ada()] {
        assert_eq!(lab.talk.state(), ConversationState::Replying);
        assert_eq!(lab.talk.engine.background_count(), 1);
        lab.talk.advance(TEN_MINUTES);
        assert_ne!(lab.talk.state(), ConversationState::Replying);
        assert_eq!(lab.talk.engine.background_count(), 0);
    }
}

/// What she asks begins a turn with nothing in it; the model is called on once she is back.
#[test]
fn the_first_thing_the_model_does_behind_a_question_is_a_wake() {
    for calls in [false, true] {
        let mut lab = working();
        lab.agy.sends_off(&mut lab.talk, "Ada");
        lab.agy.fails(&mut lab.talk, BAD, false);
        lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
        lab.talk.answers("allow", None);
        lab.agy.serve(&mut lab.talk);
        lab.agy.helper_call_is_done(&mut lab.talk, 0);
        lab.agy.helper_is_done(&mut lab.talk, 0);
        if calls {
            lab.agy.calls(&mut lab.talk, "test", false);
            lab.agy.is_done(&mut lab.talk, "fine");
        }
        lab.says("She is back.");
        lab.agy.ends(&mut lab.talk);
        lab.talk.advance(5_000);
        assert_eq!(lab.talk.subagents(), [r#""Ada" Done, make Done"#]);
        assert_eq!(lab.talk.state(), ConversationState::Idle);
    }
}

/// The model is called on once, and one of two is done.
#[test]
fn one_that_is_done_is_counted_once() {
    for asks in [false, true] {
        let mut lab = working();
        lab.agy.sends_off(&mut lab.talk, "Ada");
        lab.agy.sends_off(&mut lab.talk, "Bob");
        lab.agy.fails(&mut lab.talk, BAD, false);
        if asks {
            lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
            lab.talk.answers("allow", None);
            lab.agy.serve(&mut lab.talk);
            lab.agy.helper_call_is_done(&mut lab.talk, 0);
        }
        lab.agy.helper_is_done(&mut lab.talk, 0);
        lab.says("One is back.");
        let count = |lab: &Lab| {
            let listed = lab.talk.subagents().into_iter();
            listed.filter(|one| one.contains("\" Running")).count()
        };
        assert_eq!(count(&lab), 2, "asks {asks}");
        lab.agy.ends(&mut lab.talk);
        lab.talk.advance(5_000);
        lab.agy.helper_is_done(&mut lab.talk, 0);
        lab.says("Both are.");
        lab.agy.ends(&mut lab.talk);
        lab.talk.advance(5_000);
        assert_eq!(count(&lab), 0, "asks {asks}");
        assert_eq!(lab.talk.state(), ConversationState::Idle, "asks {asks}");
    }
}

/// `agy` answers the message whose tool was turned down once she is done, and says nothing else.
#[test]
fn the_late_answer_to_a_message_says_that_all_are_done() {
    let mut lab = refused_beside_ada();
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    let first = lab.talk.last("session/prompt").expect("a message");
    let answer = json!({ "stopReason": "end_turn" });
    lab.talk.answer(&first["id"], answer);
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done, make Done"#]);
    assert_ne!(lab.talk.state(), ConversationState::Replying);
}

/// She was refused something, and what she had sent off works on with no turn.
#[test]
fn what_a_refused_one_sent_off_is_at_work() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.fails(&mut lab.talk, BAD, false);
    lab.agy.helper_sends_off(0);
    lab.agy.helper_calls(&mut lab.talk, 1, "test", false);
    lab.agy.helper_call_is_done(&mut lab.talk, 1);
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    lab.talk.answers("deny", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(2_000);
    lab.agy.helper_calls(&mut lab.talk, 0, "look", false);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
    let listed = lab.talk.subagents();
    let is_at_work = |one: &String| one.contains("\" Running, ") && one.contains("look Running");
    assert!(listed.iter().any(is_at_work), "{listed:?}");
    lab.talk.stop().expect("a stop");
    // Her question began a turn, whose end `agy` does not tell.
    lab.talk.advance(2_000);
    let is_running = |one: &String| one.contains("Running");
    let listed = lab.talk.subagents();
    assert!(!listed.iter().any(is_running), "{listed:?}");
    // What was on its way as the person stopped does not begin anything.
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    lab.agy.helper_calls(&mut lab.talk, 0, "late", false);
    let listed = lab.talk.subagents();
    assert!(!listed.iter().any(is_running), "{listed:?}");
    assert_ne!(lab.talk.state(), ConversationState::Replying);
}

/// Nobody counted that one as it was sent off: it is not over with the one that was refused.
#[test]
fn what_a_refused_one_sent_off_is_not_over_with_it() {
    let mut lab = failed_beside_ada();
    lab.agy.helper_sends_off(0);
    lab.agy.helper_calls(&mut lab.talk, 1, "test", false);
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    lab.agy.helper_calls(&mut lab.talk, 0, "look", true);
    lab.talk.answers("deny", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(QUIET);
    let listed = [
        r#""Ada" Stopped, make Done, look Stopped refused"#,
        r#""" Running, test Running"#,
    ];
    assert_eq!(lab.talk.subagents(), listed);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
}

/// What it runs may take longer than that.
#[test]
fn one_that_was_forgotten_is_at_work_once_it_does_something() {
    let mut lab = failed_beside_ada();
    lab.talk.advance(TEN_MINUTES);
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done, make Stopped"#]);
    assert_eq!(lab.talk.state(), ConversationState::Failed);
    lab.talk.advance(TEN_MINUTES);
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    lab.agy.helper_calls(&mut lab.talk, 0, "test", false);
    let listed = [r#""Ada" Running, make Done, test Running"#];
    assert_eq!(lab.talk.subagents(), listed);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
}

/// Something else had called the model on, which was taken for her end. She works on, and the
/// model speaks of her once the turn is over: that is a turn of its own, also when read again.
#[test]
fn one_that_was_taken_to_be_done_too_early_still_calls_the_model_on() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.says("She looks.");
    lab.agy.ends(&mut lab.talk);
    lab.agy.is_woken();
    lab.says("The hour is over.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done"#]);
    lab.agy.fails(&mut lab.talk, BAD, false);
    lab.agy.helper_is_done(&mut lab.talk, 0);
    lab.says("She is back.");
    lab.agy.ends(&mut lab.talk);
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    let rows = lab.rows();
    assert_eq!(lab.taken_up().rows(), rows);
}

/// The same while she runs something: she cannot be done, and the model was called on for
/// something else.
#[test]
fn one_that_runs_something_is_not_taken_to_be_done() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.says("She looks.");
    lab.agy.helper_calls(&mut lab.talk, 0, "make", false);
    lab.agy.ends(&mut lab.talk);
    lab.agy.is_woken();
    lab.says("The hour is over.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running, make Running"#]);
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    lab.agy.helper_is_done(&mut lab.talk, 0);
    lab.reply("She is back.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done, make Done"#]);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// The model is called on by the first of them, in vain, and right behind that by the second.
#[test]
fn a_request_that_fails_with_nobody_waiting_is_no_word_of_the_models() {
    for calls in [false, true] {
        let mut lab = working();
        lab.agy.sends_off(&mut lab.talk, "Ada");
        lab.agy.sends_off(&mut lab.talk, "Bob");
        lab.says("They look.");
        lab.agy.fails(&mut lab.talk, BAD, false);
        lab.agy.helper_is_done(&mut lab.talk, 0);
        lab.agy.fails(&mut lab.talk, BAD, false);
        lab.talk.advance(500);
        lab.agy.helper_is_done(&mut lab.talk, 0);
        if calls {
            lab.agy.calls(&mut lab.talk, "make", false);
            lab.agy.is_done(&mut lab.talk, "fine");
        }
        lab.says("Both are back.");
        lab.agy.ends(&mut lab.talk);
        lab.talk.advance(QUIET);
        assert_eq!(lab.talk.state(), ConversationState::Idle);
        let picture = lab.talk.picture();
        let count = |words: &str| {
            let lines = picture.iter().filter(|line| line.starts_with(words));
            lines.count()
        };
        assert_eq!(count("notice turn_error"), 2, "{picture:#?}");
        assert_eq!(count("end error"), 2, "{picture:#?}");
        assert_eq!(count("end done"), 1, "{picture:#?}");
        let rows = lab.rows();
        assert!(!rows.iter().any(|row| row.contains("executor error")));
        assert_eq!(lab.taken_up().rows(), rows);
    }
}

/// The person may be away for long: the one that asks waits, and is heard of behind that.
#[test]
fn one_that_asks_is_not_forgotten_with_the_turn() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    let cards = lab.talk.waiting_cards();
    assert_eq!(cards.len(), 1);
    lab.talk.advance(3_600_000);
    lab.agy.fails(&mut lab.talk, BAD, false);
    assert_eq!(lab.talk.waiting_cards(), cards);
    assert_eq!(lab.talk.answered("ask-1"), None);
    lab.talk.advance(3_600_000);
    assert_eq!(lab.talk.state(), ConversationState::NeedsApproval);

    lab.talk.answers("allow", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(2_000);
    lab.send("And now?");
    assert_eq!(
        lab.agy.asked().last(),
        Some(&"And now?"),
        "it goes beside her work"
    );
    lab.agy.helper_call_is_done(&mut lab.talk, 0);
    lab.says("She works.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Running, make Done"#]);
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_is_done(&mut lab.talk, 0);
    lab.reply("She is back.");
    assert_eq!(lab.talk.subagents(), [r#""Ada" Done, make Done"#]);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

#[test]
fn the_official_ones_go_on_where_the_model_failed() {
    let is_message = |line: &Line| line.message["method"] == "session/prompt";
    let mut talk = Player::new(Sample::read("subfail").of("a")).play_with_waits(is_message);
    let expected = [
        r#""Late" Stopped, echo late Stopped refused"#,
        r#""Late" Done, echo late Done"#,
    ];
    assert_eq!(talk.subagents(), expected);
    let picture = talk.picture();
    let count = |words: &str| {
        picture
            .iter()
            .filter(|line| line.starts_with(words))
            .count()
    };
    assert_eq!(count("card deny") + count("card allow"), 2, "{picture:#?}");
    assert_eq!(count("notice turn_error"), 3, "{picture:#?}");
    assert_eq!(count("end error"), 3, "{picture:#?}");
    let last = &picture[picture.len() - 3..];
    assert_eq!(last, ["said next", "end done 10", "-- idle"]);
}

/// With a server beside them `agy` says of no turn that it is over: one that was refused something
/// is not waited for.
#[test]
fn a_refused_one_keeps_nothing() {
    let mut lab = Lab::of(PersonMessages::AfterTurn);
    lab.send("Go.");
    lab.agy.calls(&mut lab.talk, "server", false);
    lab.agy.goes_behind(false);
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.says("She looks.");
    lab.agy.ends(&mut lab.talk);
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    lab.talk.answers("deny", None);
    lab.agy.serve(&mut lab.talk);
    lab.talk.advance(QUIET);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

#[test]
fn the_model_ends_them() {
    let mut lab = working();
    lab.agy.sends_off(&mut lab.talk, "Ada");
    lab.agy.sends_off(&mut lab.talk, "Bob");
    lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
    let card = lab.talk.waiting_cards();
    assert_eq!(card.len(), 1);
    lab.agy.ends_all(&mut lab.talk);
    assert_eq!(lab.talk.waiting_cards(), [""; 0], "nobody asks any more");
    let withdrawn = lab.talk.answered("ask-1").expect("an answer");
    assert_eq!(withdrawn["outcome"]["outcome"], "cancelled");
    let listed = [
        r#""Ada / Bob" Stopped, make Error"#,
        r#""Ada / Bob" Stopped"#,
    ];
    assert_eq!(lab.talk.subagents(), listed);

    lab.agy.sends_off(&mut lab.talk, "Cid");
    lab.agy.helper_calls(&mut lab.talk, 0, "test", false);
    lab.agy.ends_one(&mut lab.talk, 0);
    assert_eq!(lab.talk.subagents()[2], r#""Cid" Stopped, test Error"#);
    lab.reply("All are gone.");
    assert_eq!(lab.talk.state(), ConversationState::Idle);
}

/// What the person stops ends them all, and so does the end of the program.
#[test]
fn a_stop_ends_them() {
    for is_stopped in [true, false] {
        let mut lab = working();
        lab.agy.sends_off(&mut lab.talk, "Ada");
        lab.says("She looks.");
        lab.agy.helper_calls(&mut lab.talk, 0, "make", true);
        if is_stopped {
            lab.talk.stop().expect("a stop");
            lab.agy.serve(&mut lab.talk);
        } else {
            lab.agy.dies();
            lab.talk.fact(cm_chat::agy::AgyFact::RelayLost);
        }
        assert_eq!(lab.talk.waiting_cards(), [""; 0]);
        let listed = lab.talk.subagents();
        assert!(!listed[0].contains("Running"), "{listed:?}");
        assert_eq!(listed.len(), 1, "{listed:?}");
    }
}

/// `agy` knows no such kind.
#[test]
fn one_that_was_never_sent_off() {
    let mut lab = working();
    let args = json!({ "Role": "Ada", "TypeName": "nobody", "Prompt": "Do it." });
    for status in ["in_progress", "failed"] {
        lab.talk.call("call-1", "invoke_subagent", &args, status);
    }
    assert_eq!(lab.talk.subagents(), [r#""Ada" Failed"#]);
}

#[test]
fn the_official_ones() {
    let mut talk = Player::new(Sample::read("subs").of("a")).play();
    let expected = [
        r#""Slow / Quick" Done, echo quick Done"#,
        r#""Slow / Quick" Done, echo slow Done"#,
        r#""Child" Done, echo child Done"#,
        r#""" Done, echo deep Done"#,
        r#""Bad / Good" Stopped, echo bad Stopped refused"#,
        r#""Bad / Good" Done, echo good Done"#,
        r#""Bad" Stopped, echo bad Stopped refused"#,
        r#""Long" Stopped, sleep 30 Stopped"#,
        r#""Asker" Stopped, echo asker Error"#,
    ];
    assert_eq!(talk.subagents(), expected);
    let picture = talk.picture();
    let ends: Vec<&String> = picture
        .iter()
        .filter(|line| line.starts_with("end"))
        .collect();
    assert_eq!(ends.len(), 7, "{picture:#?}");
    assert!(
        ends.iter().all(|line| line.starts_with("end done")),
        "{ends:?}"
    );
    assert_eq!(picture.last().map(String::as_str), Some("-- idle"));
}
