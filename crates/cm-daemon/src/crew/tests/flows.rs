//! Whole flows across the board, the scheduler, reviews, variants and the inbox.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_proto::{
    AnswerCrewAsk, AnswerCrewTask, ApproveCrewCommand, CrewAskKind, CrewAskTarget, CrewClosedHow,
    CrewSpeaker, CrewTaskState, CrewWaitReason,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::play::Played;
use super::{Fixture, fixture};
use crate::crew::actions::By;
use crate::crew::engine::{End, Input, Start};

#[tokio::test(start_paused = true)]
async fn a_task_waiting_for_a_chat_starts_once_it_is_moved_to_an_agent() {
    let fixture = fixture().await;
    let task = fixture.start("Front").await;
    let run = fixture.engines.next().await;
    fixture.engines.room.store(0, Ordering::SeqCst);
    run.end(End::ChatsFull);
    fixture
        .until_that(&task, |view| {
            view.wait
                .as_ref()
                .is_some_and(|wait| wait.reason == CrewWaitReason::Chats)
        })
        .await;

    // An agent takes none of the crew's conversations.
    fixture
        .lead("move", json!({"task": task, "member": "Codex"}))
        .await
        .unwrap();
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Working, "{view:?}");
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// Two variants of one task and one that waits for the first of them, which is done; the other
/// still works in the run given back.
async fn fan_out_with_a_dependent(fixture: &Fixture) -> (String, Played, String) {
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [{"title": "Pick", "spec": "All of it.", "members": ["Codex", "Front"]}]}),
        )
        .await
        .unwrap();
    let first = answer["tasks"][0]["id"].as_str().unwrap().to_owned();
    let after = fixture
        .start_with("Codex", json!({"depends_on": [first]}))
        .await;
    let mut run = fixture.engines.next().await;
    let mut other = fixture.engines.next().await;
    if run.spec.task != first {
        std::mem::swap(&mut run, &mut other);
    }
    run.started("s-1").await;
    fixture
        .member(&first, "report", done("Done one way."))
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&first, CrewTaskState::Done).await;
    run.end(End::Stopped);
    fixture.read_news().await;
    (first, other, after)
}

fn done(conclusion: &str) -> Value {
    json!({"standing": "done", "conclusion": conclusion})
}

async fn goes_over(fixture: &Fixture, after: &str, to: &str) {
    fixture
        .until_that(after, |view| view.depends_on == [to.to_owned()])
        .await;
    // Passes and news come and go.
    tokio::time::sleep(Duration::from_secs(61)).await;
    let news = fixture.news();
    assert!(!news.contains("discarded"), "{news}");
}

#[tokio::test(start_paused = true)]
async fn what_waited_for_a_variant_the_lead_discards_waits_for_the_other_unremarked() {
    let fixture = fixture().await;
    let (first, other, after) = fan_out_with_a_dependent(&fixture).await;
    let closed = fixture
        .lead("close", json!({"task": first, "how": "discarded"}))
        .await
        .unwrap();
    let next = closed["next"].as_str().unwrap();
    assert!(!next.contains(&after), "it was not left waiting: {next}");
    goes_over(&fixture, &after, &other.spec.task).await;
}

#[tokio::test(start_paused = true)]
async fn what_waited_for_a_variant_the_person_discards_waits_for_the_other_unremarked() {
    let fixture = fixture().await;
    let (first, other, after) = fan_out_with_a_dependent(&fixture).await;
    fixture
        .crew
        .close_task_by(&first, CrewClosedHow::Discarded, false, By::You)
        .await
        .unwrap();
    goes_over(&fixture, &after, &other.spec.task).await;
}

#[tokio::test(start_paused = true)]
async fn a_fix_under_way_still_goes_back_to_its_reviewer_after_a_restart() {
    let mut fixture = fixture().await;
    let (author, work) = fixture.playing("Front").await;
    fixture
        .member(&author, "report", done("Built it."))
        .await
        .unwrap();
    work.turn_ended("done").await;
    fixture.until(&author, CrewTaskState::Done).await;
    work.end(End::Stopped);

    let review = fixture
        .start_with("Codex", json!({"review_of": author}))
        .await;
    let look = fixture.engines.next().await;
    look.started("s-2").await;
    let verdict = json!({
        "standing": "done",
        "conclusion": "One thing to fix.",
        "verdict": "fix_then_merge",
        "comments": [{"file": "src/a.rs", "line": 3, "text": "Off by one."}],
    });
    fixture.member(&review, "report", verdict).await.unwrap();
    look.turn_ended("reviewed").await;
    fixture.until(&review, CrewTaskState::Done).await;
    look.end(End::Stopped);
    fixture
        .lead("send", json!({"from_review": review, "text": "Fix it."}))
        .await
        .unwrap();

    let mut fixing = fixture.engines.next().await;
    assert_eq!(fixing.spec.task, author);
    let crew = Arc::clone(&fixture.crew);
    let closing = tokio::spawn(async move { crew.shutdown().await });
    assert!(matches!(fixing.heard().await, Input::Stop));
    fixing.end(End::Stopped);
    closing.await.unwrap();
    fixture.restart().await;

    let resumed = fixture.engines.next().await;
    assert_eq!(resumed.spec.task, author);
    let Start::Resume {
        message: Some(comments),
        ..
    } = &resumed.spec.start
    else {
        panic!("{:?}", resumed.spec.start);
    };
    assert!(
        comments.text.contains("Off by one."),
        "the comments it did not read come again: {}",
        comments.text
    );
    resumed.started("s-1").await;
    resumed.delivered(&comments.id).await;
    fixture
        .member(&author, "report", done("Fixed it."))
        .await
        .unwrap();
    resumed.turn_ended("fixed").await;

    let again = fixture.engines.next().await;
    assert_eq!(again.spec.task, review);
    let Start::Resume {
        message: Some(back),
        ..
    } = &again.spec.start
    else {
        panic!("{:?}", again.spec.start);
    };
    assert!(back.text.contains("round 2 of 3"), "{}", back.text);
    assert!(back.text.contains("Fixed it."), "{}", back.text);
}

/// What of the goal waits for the person, and the number its goal shows.
async fn waiting_for_you(fixture: &Fixture) -> (Vec<String>, u32) {
    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
    let kinds = inbox
        .items
        .iter()
        .map(|item| format!("{:?}", item.kind))
        .collect::<Vec<_>>();
    let counts = fixture.crew.goal_view(&fixture.goal).unwrap().counts;
    (kinds, counts.needs_you)
}

#[tokio::test(start_paused = true)]
async fn what_the_person_handles_leaves_the_inbox_and_the_count() {
    let fixture = fixture().await;
    let (asker, asked) = fixture.playing("Front").await;
    fixture
        .member(&asker, "ask", json!({"question": "Buy it?", "to": "you"}))
        .await
        .unwrap();
    asked.turn_ended("asked").await;
    let (runner, ran) = fixture.playing("Codex").await;
    let command = json!({"question": "May I?", "command": "git push", "to": "you"});
    fixture.member(&runner, "ask", command).await.unwrap();
    ran.turn_ended("asked").await;
    let (writer, wrote) = fixture.playing("Codex").await;
    let report = json!({"standing": "done", "conclusion": "Done.", "for_boss": "Pick a name."});
    fixture.member(&writer, "report", report).await.unwrap();
    wrote.turn_ended("done").await;
    fixture.until(&writer, CrewTaskState::Done).await;
    fixture
        .lead(
            "ask_user",
            json!({"question": "Which way?", "options": ["Left", "Right"]}),
        )
        .await
        .unwrap();
    fixture.until(&asker, CrewTaskState::Asking).await;
    fixture.until(&runner, CrewTaskState::Asking).await;
    for _ in 0..2000 {
        if waiting_for_you(&fixture).await.1 == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let (mut kinds, count) = waiting_for_you(&fixture).await;
    kinds.sort();
    assert_eq!(kinds, ["Approval", "Ask", "Question", "Report"]);
    assert_eq!(count, 4);

    let question = fixture.view(&asker).await.question.unwrap().id;
    let answer = AnswerCrewTask {
        task: asker.clone(),
        question,
        answer: "No.".into(),
    };
    fixture.crew.answer(answer, CrewSpeaker::You).await.unwrap();
    assert_eq!(waiting_for_you(&fixture).await.1, 3);

    let question = fixture.view(&runner).await.question.unwrap().id;
    let approve = ApproveCrewCommand {
        task: runner.clone(),
        question,
        approve: true,
        note: None,
        always: false,
    };
    fixture
        .crew
        .approve(approve, CrewSpeaker::You)
        .await
        .unwrap();
    assert_eq!(waiting_for_you(&fixture).await.1, 2);

    let asks = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    let by_kind = |kind| {
        asks.iter()
            .find(|ask| ask.kind == kind)
            .map(|ask| ask.id.clone())
            .unwrap()
    };
    let answered = AnswerCrewAsk {
        goal: fixture.goal.clone(),
        ask: by_kind(CrewAskKind::Question),
        answer: "Left".into(),
    };
    fixture.crew.answer_ask(answered).await.unwrap();
    let handled = CrewAskTarget {
        goal: fixture.goal.clone(),
        ask: by_kind(CrewAskKind::Report),
    };
    fixture.crew.dismiss_ask(handled).await.unwrap();
    assert_eq!(waiting_for_you(&fixture).await, (Vec::new(), 0));
}
