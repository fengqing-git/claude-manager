//! Declining a question card, and answers as a conversation rebuilt from the bridge's log learns
//! them: whole when this daemon gave them, in words otherwise.

mod support;

use cm_chat::conversation::CommandRefused;
use cm_chat_proto::{
    CardAnswer, CardState, ChatCommandResult, ItemBody, PermissionModeId, PlanDecision,
    QuestionAnswer, RequestError, ViewerKind,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use support::{Harness, turn_start};

fn question_request(id: &str) -> Value {
    json!({ "type": "permission", "id": id, "kind": "question", "tool": "AskUserQuestion",
        "input": { "questions": [{ "question": "Which database?", "options": [{ "label": "Postgres" }, { "label": "SQLite" }] }] } })
}

fn plan_request(id: &str) -> Value {
    json!({ "type": "permission", "id": id, "kind": "plan", "tool": "ExitPlanMode", "input": { "plan": "1. Fix" } })
}

fn bash_request(id: &str) -> Value {
    json!({ "type": "permission", "id": id, "kind": "permission", "tool": "Bash", "input": { "command": "npm test" },
        "suggestions": [{ "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "npm test" }], "behavior": "allow", "destination": "localSettings" }] })
}

fn answer(card: &str, answer: Value) -> Value {
    json!({ "kind": "answer", "card": card, "answer": answer })
}

fn card_state(harness: &Harness, card: &str) -> CardState {
    let item = harness
        .items()
        .into_iter()
        .find(|item| item.id == card)
        .expect("the card");
    match item.body {
        ItemBody::Card(card) => card.state,
        other => panic!("not a card: {other:?}"),
    }
}

fn answer_in(state: CardState) -> (CardAnswer, Option<String>) {
    match state {
        CardState::Answered { answer, label, .. } => (answer, label),
        other => panic!("not answered: {other:?}"),
    }
}

#[test]
fn declines_a_question_the_person_skips() {
    let mut harness = Harness::started();
    harness.lines(vec![turn_start("t"), question_request("8")]);
    let skip = json!({ "kind": "question", "answers": [], "isSkipped": true });
    assert_eq!(
        harness
            .command("k1", answer("request-8", skip.clone()))
            .ok(),
        Some(ChatCommandResult::Done)
    );
    let sent = harness.sent("answer");
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0]["decision"].as_str(), sent[0].get("answers")),
        (Some("deny"), None)
    );
    let skipped = CardAnswer::Question {
        answers: Vec::new(),
        is_skipped: true,
    };
    assert_eq!(answer_in(card_state(&harness, "request-8")).0, skipped);
    assert_eq!(harness.viewer().status.expect("a status").need, None);
    // Only a viewer given `skipQuestions` may skip.
    let mut phone = Harness::started();
    phone.lines(vec![turn_start("t"), question_request("8")]);
    let refused = phone.command_from(
        ViewerKind::Phone,
        "k1",
        answer("request-8", skip),
        Vec::new(),
    );
    assert!(
        matches!(
            refused,
            Err(CommandRefused::Invalid(RequestError::Unsupported(
                "skipQuestions"
            )))
        ),
        "{refused:?}"
    );
    let both = phone.raw_command(
        ViewerKind::Desktop,
        "k2",
        answer(
            "request-8",
            json!({ "kind": "question", "answers": [{ "labels": ["Postgres"] }], "isSkipped": true }),
        ),
    );
    assert!(
        matches!(both, Err(CommandRefused::Invalid(RequestError::Invalid(_)))),
        "{both:?}"
    );
}

/// Answers a card in one conversation and replays the bridge's lines into another, with the
/// `answered` line the bridge writes for the answer it was sent.
fn rebuilt(request: Value, card: &str, given: Value) -> (CardState, CardState) {
    let mut first = Harness::started();
    first.lines(vec![turn_start("t"), request.clone()]);
    assert!(first.command("k1", answer(card, given)).is_ok());
    let sent = first.sent("answer").pop().expect("an answer");
    let mut answered =
        json!({ "type": "answered", "id": sent["id"], "decision": sent["decision"] });
    if let Some(label) = sent.get("label") {
        answered["label"] = label.clone();
    }
    let mut second = Harness::started();
    second.lines(vec![turn_start("t"), request, answered]);
    (card_state(&first, card), card_state(&second, card))
}

#[test]
fn rebuilds_from_the_bridges_log_the_whole_answer_it_gave() {
    let cases = [
        (
            question_request("8"),
            "request-8",
            json!({ "kind": "question", "answers": [{ "labels": ["SQLite"], "other": "for now" }] }),
        ),
        (
            question_request("8"),
            "request-8",
            json!({ "kind": "question", "answers": [], "isSkipped": true }),
        ),
        (
            plan_request("9"),
            "request-9",
            json!({ "kind": "plan", "decision": { "kind": "approve", "then": "auto" } }),
        ),
        (
            plan_request("9"),
            "request-9",
            json!({ "kind": "plan", "decision": { "kind": "keepPlanning", "note": "split it" } }),
        ),
        (
            bash_request("7"),
            "request-7",
            json!({ "kind": "permission", "decision": "allow", "option": 0 }),
        ),
        (
            bash_request("7"),
            "request-7",
            json!({ "kind": "permission", "decision": "deny", "note": "not on main" }),
        ),
    ];
    for (request, card, given) in cases {
        let (answered, replayed) = rebuilt(request, card, given.clone());
        let (answer, label) = answer_in(replayed);
        assert_eq!(answer, answer_in(answered).0, "{given}");
        assert_eq!(label, None, "{given}");
    }
    let (_, plan) = rebuilt(
        plan_request("9"),
        "request-9",
        json!({ "kind": "plan", "decision": { "kind": "approve", "then": "acceptEdits" } }),
    );
    assert_eq!(
        answer_in(plan).0,
        CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::AcceptEdits
            }
        }
    );
}

#[test]
fn keeps_the_words_of_an_answer_it_did_not_give() {
    let mut harness = Harness::started();
    harness.lines(vec![
        turn_start("t"),
        question_request("8"),
        json!({ "type": "answered", "id": "8", "decision": "allow", "label": "Postgres" }),
    ]);
    let (answer, label) = answer_in(card_state(&harness, "request-8"));
    assert_eq!(
        answer,
        CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: false
        }
    );
    assert_eq!(label.as_deref(), Some("Postgres"));
    // A label of the daemon's kind that does not fit the card says nothing.
    let mut wrong = Harness::started();
    let label = serde_json::to_string(&CardAnswer::Question {
        answers: vec![QuestionAnswer {
            labels: vec!["Postgres".to_owned()],
            other: None,
        }],
        is_skipped: false,
    })
    .expect("serializes");
    wrong.lines(vec![
        turn_start("t"),
        plan_request("9"),
        json!({ "type": "answered", "id": "9", "decision": "allow", "label": label }),
    ]);
    let (answer, kept) = answer_in(card_state(&wrong, "request-9"));
    assert_eq!(
        answer,
        CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::Unknown
            }
        }
    );
    assert_eq!(kept, None);
}
