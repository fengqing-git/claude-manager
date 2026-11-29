//! Typed questions end to end with the scripted helper Linux: the worker asks, its run stops
//! and frees its place, the right party answers, and the same conversation goes on.
#![cfg(unix)]

use std::time::Duration;

use cm_proto::{
    Signal, TeamHistoryEntry, TeamJobState, TeamNotificationKind, TeamQuestionTo, TeamSpeaker,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::UnboundedReceiver;

use super::Ask;
use crate::team::testing::FakeClaude;
use crate::team::tests::{Fixture, SESSION, fixture, result, tool_result, tool_use};

fn asked(arguments: Value) -> Ask {
    serde_json::from_value(arguments).unwrap()
}

async fn next(claudes: &mut UnboundedReceiver<FakeClaude>) -> FakeClaude {
    tokio::time::timeout(Duration::from_secs(20), claudes.recv())
        .await
        .expect("a run starts")
        .expect("the fake Linux is there")
}

/// A started task whose worker asks while its `ask` call is under way; the run then stops.
async fn asking(fixture: &mut Fixture, question: Value) -> (String, FakeClaude) {
    fixture.team.start_scheduler();
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .say(tool_use("q", "mcp__task__ask", question.clone()))
        .await;
    let answer = fixture
        .team
        .ask_question(&job, asked(question))
        .await
        .unwrap();
    assert_eq!(answer["asked"], true, "{answer}");
    let pausing = fixture.team.job(&job).unwrap();
    assert_eq!(pausing.state, TeamJobState::Pausing);
    assert!(pausing.question.is_some());
    claude.say(tool_result("q")).await;
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::WaitingAnswer)
        .await;
    (job, claude)
}

#[tokio::test]
async fn a_question_to_the_owner_waits_for_the_person_and_wakes_nobody_else() {
    let mut fixture = fixture().await;
    let (job, claude) = asking(
        &mut fixture,
        json!({"question": "Which API version?", "options": ["v1", "v2"], "to": "owner",
            "kind": "decision", "evidence": "Both are in openapi/"}),
    )
    .await;
    let waiting = fixture.team.job(&job).unwrap();
    let question = waiting.question.clone().unwrap();
    assert_eq!(question.to, TeamQuestionTo::Owner);
    assert_eq!(question.options, ["v1", "v2"]);
    assert!(
        fixture.team.notifications().await.is_empty(),
        "the main account's conversation is not woken"
    );
    let (refused, is_error) = fixture
        .call("answer", json!({"job": "T-0001", "answer": "v2"}))
        .await;
    assert!(is_error);
    assert!(refused["error"].as_str().unwrap().contains("for the user"));
    let (seen, _) = fixture.call("get_task", json!({"job": "T-0001"})).await;
    assert_eq!(seen["state"], "waiting_answer");
    assert_eq!(seen["question"]["to"], "owner");
    assert_eq!(seen["question"]["options"], json!(["v1", "v2"]));

    let stale = fixture
        .team
        .answer_question(&job, Some("qother"), "v1", TeamSpeaker::User)
        .await;
    assert!(stale.is_err(), "an answer names its question");
    let answered = fixture
        .team
        .answer_question(&job, Some(&question.id), "v2", TeamSpeaker::User)
        .await
        .unwrap();
    assert!(answered.question.is_none());
    let mut again = next(&mut fixture.claudes).await;
    assert_eq!(
        again.option("--resume"),
        Some(SESSION),
        "the same conversation"
    );
    assert_eq!(again.cwd, claude.cwd, "the same worktree");
    assert_eq!(
        again.read_input().await,
        "[Answer to your question, from the user]\nv2"
    );
    let history = fixture.team.history(&job).await.unwrap();
    let kinds: Vec<&str> = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Question { .. } => Some("question"),
            TeamHistoryEntry::Answer(answer) => {
                assert_eq!(answer.by, TeamSpeaker::User);
                assert_eq!(answer.question, question.id);
                Some("answer")
            }
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["question", "answer"]);
}

#[tokio::test]
async fn a_question_to_the_main_account_reaches_its_conversation_and_its_answer_tool() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (job, claude) = fixture.started(json!({})).await;
    fixture
        .team
        .ask_question(
            &job,
            asked(json!({"question": "Keep the old endpoint?", "to": "main", "kind": "decision"})),
        )
        .await
        .unwrap();
    // The worker ends its turn as told, rather than being stopped.
    claude.say(result("I asked.", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::WaitingAnswer)
        .await;
    let notifications = fixture.team.notifications().await;
    assert_eq!(notifications.len(), 1, "only the question, no review");
    assert_eq!(notifications[0].kind, TeamNotificationKind::Message);
    assert_eq!(
        notifications[0].text,
        "Question for you (decision): Keep the old endpoint?\nAnswer it with the answer tool for this task."
    );
    let (listed, _) = fixture.call("list_tasks", json!({})).await;
    assert_eq!(listed["tasks"][0]["state"], "waiting_answer");
    assert_eq!(listed["tasks"][0]["question"], "asks you (answer it)");

    let (answered, is_error) = fixture
        .call("answer", json!({"job": "T-0001", "answer": "No, drop it."}))
        .await;
    assert!(!is_error, "{answered}");
    let mut again = next(&mut fixture.claudes).await;
    assert_eq!(again.option("--resume"), Some(SESSION));
    assert_eq!(
        again.read_input().await,
        "[Answer to your question, from the main account]\nNo, drop it."
    );
    let (repeat, is_error) = fixture
        .call("answer", json!({"job": "T-0001", "answer": "Again"}))
        .await;
    assert!(is_error, "{repeat}");
    assert_eq!(repeat["error"], "the task has no open question");
}

#[tokio::test]
async fn questions_are_checked_and_one_is_open_at_a_time() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    for (arguments, expected) in [
        (
            json!({"question": "  ", "to": "owner", "kind": "material"}),
            "empty",
        ),
        (
            json!({"question": "Which?", "options": ["only"], "to": "owner", "kind": "decision"}),
            "2 to 6 options",
        ),
        (
            json!({"question": "Which?", "options": ["a", "b", "c", "d", "e", "f", "g"], "to": "owner", "kind": "decision"}),
            "2 to 6 options",
        ),
        (
            json!({"question": "Which?", "options": ["a", "a"], "to": "owner", "kind": "decision"}),
            "repeat",
        ),
        (
            json!({"question": "Which?", "options": ["two\nlines", "b"], "to": "owner", "kind": "decision"}),
            "one line",
        ),
        (
            json!({"question": "x".repeat(4 * 1024 + 1), "to": "owner", "kind": "material"}),
            "longer than 4 KiB",
        ),
    ] {
        let error = fixture
            .team
            .ask_question(&job, asked(arguments))
            .await
            .unwrap_err();
        assert!(error.contains(expected), "{error}");
    }
    assert!(
        serde_json::from_value::<Ask>(json!({"question": "q", "to": "boss", "kind": "decision"}))
            .is_err()
    );
    fixture
        .team
        .ask_question(
            &job,
            asked(json!({"question": "Where is the key?", "to": "owner", "kind": "material"})),
        )
        .await
        .unwrap();
    let error = fixture
        .team
        .ask_question(
            &job,
            asked(json!({"question": "And the token?", "to": "owner", "kind": "material"})),
        )
        .await
        .unwrap_err();
    assert!(error.contains("still open"), "{error}");
    let other = fixture
        .team
        .ask_question(
            "tzzzz",
            asked(json!({"question": "Q?", "to": "owner", "kind": "material"})),
        )
        .await;
    assert!(other.is_err());
}

#[tokio::test]
async fn an_answer_given_while_the_run_stops_waits_for_it() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (job, mut claude) = fixture.started(json!({})).await;
    claude.say(tool_use("q", "mcp__task__ask", json!({}))).await;
    fixture
        .team
        .ask_question(
            &job,
            asked(json!({"question": "Ship it?", "to": "main", "kind": "review"})),
        )
        .await
        .unwrap();
    let team = std::sync::Arc::clone(&fixture.team);
    let id = job.clone();
    let answering = tokio::spawn(async move {
        team.answer_question(&id, None, "Yes", TeamSpeaker::Leader)
            .await
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!answering.is_finished(), "the run has not stopped yet");
    claude.say(tool_result("q")).await;
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    let answered = answering.await.unwrap();
    assert!(answered.is_ok(), "{answered:?}");
    let mut again = next(&mut fixture.claudes).await;
    assert_eq!(
        again.read_input().await,
        "[Answer to your question, from the main account]\nYes"
    );
}

#[tokio::test]
async fn cancelling_forgets_the_question_and_a_restart_brings_it_back() {
    let mut fixture = fixture().await;
    let (job, _claude) = asking(
        &mut fixture,
        json!({"question": "Which region?", "to": "owner", "kind": "material"}),
    )
    .await;
    // As if the daemon started again: only the history knows the question.
    fixture
        .team
        .change(&job, false, |entry| entry.job.question = None)
        .await;
    fixture.team.restore_questions().await;
    let restored = fixture.team.job(&job).unwrap();
    assert_eq!(restored.state, TeamJobState::WaitingAnswer);
    assert_eq!(restored.question.unwrap().question, "Which region?");

    let (cancelled, is_error) = fixture.call("cancel", json!({"job": "T-0001"})).await;
    assert!(!is_error, "{cancelled}");
    let job = fixture.team.job(&job).unwrap();
    assert_eq!(job.state, TeamJobState::Cancelled);
    assert!(job.question.is_none());
}
