//! What the model asks the person: the card it becomes, what `agy` is answered, and that nobody
//! waits for ever where no answer comes.

mod agy_support;

use agy_support::{Lab, Player, Sample, Talk, config};
use cm_chat::agy::{AgyFact, AgyStart};
use cm_chat::conversation::{CommandRefused, PersonMessages};
use cm_chat_proto::{ChatCommandResult, ConversationState, ViewerKind};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// The model asks `questions`, each with so many options, in a turn of its own.
fn asking_with(person: PersonMessages, questions: &[usize]) -> Talk {
    let mut config = config(AgyStart::New);
    config.person = person;
    let mut talk = Talk::started_with(config);
    talk.send("Build it.").expect("taken");
    ask(&mut talk, 1, questions);
    talk
}

fn asking(questions: &[usize]) -> Talk {
    asking_with(PersonMessages::AfterTurn, questions)
}

fn ask(talk: &mut Talk, number: u32, questions: &[usize]) {
    let id = format!("call-{number}");
    let args = json!({ "questions": [] });
    talk.call(&id, "ask_question", &args, "in_progress");
    talk.asks_questions(&format!("form-{number}"), &id, questions);
}

fn content(answer: Option<Value>) -> Value {
    let answer = answer.expect("an answer");
    assert_eq!(answer["action"], "accept");
    answer["content"].clone()
}

#[test]
fn the_person_answers() {
    let mut talk = asking(&[2, 3]);
    assert_eq!(talk.state(), ConversationState::NeedsAnswer);
    let words: Vec<String> = talk
        .asked_questions()
        .expect("questions")
        .into_iter()
        .map(|question| question.text)
        .collect();
    assert_eq!(words, ["Which 1?", "Which 2?"]);
    talk.advance(3_600_000);
    assert_eq!(
        talk.answered("form-1"),
        None,
        "it is the person's to answer"
    );
    talk.answers_questions(&[(&[1], ""), (&[0, 2], "and that")])
        .expect("answered");
    let expected = json!({ "q1": "2", "q2": ["1", "3"], "q2_other": "and that" });
    assert_eq!(content(talk.answered("form-1")), expected);
    assert_eq!(talk.state(), ConversationState::Replying);
    talk.replies(3, "Good.");
    let expected = [
        "> Build it.",
        "card answered o2, o1+o3+\"and that\"",
        "said Good.",
        "end done 10",
        "-- idle",
    ];
    assert_eq!(talk.picture(), expected, "the card is all there is of it");
}

#[test]
fn what_is_skipped_is_declined() {
    let mut talk = asking(&[2]);
    talk.answers_questions(&[]).expect("skipped");
    let declined = json!({ "action": "decline" });
    assert_eq!(talk.answered("form-1"), Some(declined));
    talk.replies(3, "Then as I think.");
    assert_eq!(talk.picture()[1], "card skipped");
}

/// One card after the other, and `agy` hears once.
#[test]
fn more_questions_than_a_card_holds() {
    let mut talk = asking(&[2; 6]);
    let four: [(&[usize], &str); 4] = [(&[0], ""); 4];
    talk.answers_questions(&four).expect("the first four");
    assert_eq!(talk.answered("form-1"), None);
    assert_eq!(talk.state(), ConversationState::NeedsAnswer);
    assert_eq!(talk.asked_questions().map(|asked| asked.len()), Some(2));
    talk.answers_questions(&[(&[1], ""), (&[], "mine")])
        .expect("the others");
    let expected = json!({
        "q1": "1", "q2": ["1"], "q3": "1", "q4": ["1"], "q5": "2", "q6_other": "mine",
    });
    assert_eq!(content(talk.answered("form-1")), expected);
    assert_eq!(talk.waiting_cards(), [""; 0]);
}

#[test]
fn whoever_answers_first_is_heard() {
    let mut talk = asking(&[2]);
    let card = talk.waiting_cards()[0].clone();
    let answer = |label: &str| {
        let answer = json!({ "kind": "question", "answers": [{ "labels": [label] }] });
        json!({ "kind": "answer", "card": card, "answer": answer })
    };
    let outcome = talk.command_from(ViewerKind::Phone, "one", &answer("o3"), Vec::new());
    assert!(
        matches!(outcome, Err(CommandRefused::AnswerMismatch)),
        "{outcome:?}"
    );
    let outcome = talk.command_from(ViewerKind::Phone, "two", &answer("o1"), Vec::new());
    assert!(
        matches!(outcome, Ok(ChatCommandResult::Done)),
        "{outcome:?}"
    );
    let outcome = talk.command(answer("o2"));
    assert!(
        matches!(outcome, Ok(ChatCommandResult::AlreadyAnswered { .. })),
        "{outcome:?}"
    );
    assert_eq!(content(talk.answered("form-1")), json!({ "q1": "1" }));
    let allow = json!({ "kind": "permission", "decision": "allow" });
    let mut talk = asking(&[2]);
    let card = talk.waiting_cards()[0].clone();
    let outcome = talk.answer_card(&card, allow);
    assert!(
        matches!(outcome, Err(CommandRefused::AnswerMismatch)),
        "{outcome:?}"
    );
}

#[test]
fn two_forms_at_once() {
    let mut talk = asking(&[2]);
    ask(&mut talk, 2, &[3]);
    let cards = talk.waiting_cards();
    assert_eq!(cards.len(), 2);
    let second = json!({ "kind": "question", "answers": [{ "labels": ["o3"] }] });
    talk.answer_card(&cards[1], second).expect("the second one");
    assert_eq!(content(talk.answered("form-2")), json!({ "q1": "3" }));
    assert_eq!(talk.answered("form-1"), None);
    assert_eq!(talk.waiting_cards(), cards[..1]);
}

#[test]
fn a_stop_lets_go_of_it() {
    let mut talk = asking(&[2]);
    talk.stop().expect("a stop");
    let cancelled = json!({ "action": "cancel" });
    assert_eq!(talk.answered("form-1"), Some(cancelled.clone()));
    // One that was on its way.
    ask(&mut talk, 2, &[2]);
    assert_eq!(talk.answered("form-2"), Some(cancelled));
    let prompt = talk.last("session/prompt").expect("a message");
    talk.answer(&prompt["id"], json!({ "stopReason": "cancelled" }));
    let expected = [
        "> Build it.",
        "card cancelled",
        "notice turn_stopped",
        "end stopped 0",
        "-- idle",
    ];
    assert_eq!(talk.picture(), expected);
}

/// The program is gone, or the app: nobody hears an answer any more.
#[test]
fn it_does_not_outlive_the_program() {
    let mut talk = asking(&[2]);
    let card = talk.waiting_cards()[0].clone();
    talk.fact(AgyFact::RelayExited);
    assert_eq!(talk.waiting_cards(), [""; 0]);
    let late = json!({ "kind": "question", "answers": [{ "labels": ["o1"] }] });
    let outcome = talk.answer_card(&card, late);
    assert!(matches!(outcome, Err(CommandRefused::Ended)), "{outcome:?}");

    let mut lab = Lab::new();
    lab.send("Build it.");
    lab.agy.asks(&mut lab.talk, 2);
    assert_eq!(lab.talk.state(), ConversationState::NeedsAnswer);
    let mut lab = lab.killed();
    assert_eq!(lab.talk.waiting_cards(), [""; 0]);
    assert_eq!(lab.talk.state(), ConversationState::Idle);
    lab.turn("Again.", "Yes.");
    assert!(lab.rows().iter().any(|row| row.ends_with("said Yes.")));
}

/// Where the person is answered at once their message stops a turn that works on, but not one
/// that waits for them.
#[test]
fn a_message_waits_for_the_answer() {
    let mut talk = asking_with(PersonMessages::AtOnce, &[2]);
    talk.send("And make it blue.").expect("taken");
    talk.advance(120_000);
    assert_eq!(talk.last("session/cancel"), None);
    assert_eq!(talk.prompts(), ["Build it."]);
    talk.answers_questions(&[(&[0], "")]).expect("answered");
    let args = json!({ "questions": [] });
    talk.call("call-1", "ask_question", &args, "completed");
    talk.replies(3, "Good.");
    assert_eq!(talk.prompts(), ["Build it.", "And make it blue."]);
}

/// A form nobody can fill in here, and one that comes with no turn.
#[test]
fn what_is_no_card_is_let_go_of_at_once() {
    let mut talk = Talk::started();
    talk.asks_questions("early", "call-0", &[2]);
    assert_eq!(talk.answered("early"), Some(json!({ "action": "cancel" })));
    talk.send("Build it.").expect("taken");
    let session = talk.session();
    for (id, params) in [
        (
            "url",
            json!({ "mode": "url", "url": "https://example.com" }),
        ),
        (
            "own",
            json!({ "mode": "form", "requestedSchema": { "properties": { "name": { "type": "string" } } } }),
        ),
    ] {
        let mut params = params;
        params["sessionId"] = json!(session);
        talk.feed(json!({ "id": id, "method": "elicitation/create", "params": params }));
        assert_eq!(talk.answered(id), Some(json!({ "action": "decline" })));
    }
    let picture = talk.picture();
    assert_eq!(picture[1..3], ["notice agy_question_declined"; 2]);
}

/// What the official one asks, and how its turns go on.
#[test]
fn the_official_one_asks() {
    let expected = "\
> message 1
card answered red+\"typed\", small+\"typed\"
said thanks
end done 20
> message 2
card skipped
said fine
end done 20
> message 3
card cancelled
notice turn_stopped
end stopped 10
> message 4
said alive
end done 10
-- idle";
    let mut talk = Player::new(Sample::read("ask").of("a")).play();
    assert_eq!(talk.picture().join("\n"), expected);
    let filled = json!({ "q1_other": "typed", "q2": ["1"], "q2_other": "typed" });
    assert_eq!(content(talk.answered("1")), filled);
}
