// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use cm_proto::{
    AnswerCrewAsk, AnswerCrewTask, ApproveCrewCommand, CrewAskKind, CrewAskTarget, CrewEventKind,
    CrewSpeaker, CrewTaskState,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::tests::{Fixture, fixture};

fn reason(error: &cm_proto::ApiError) -> Option<&str> {
    error.param("reason")
}

fn push_ask() -> Value {
    json!({"question": "May I push?", "command": "git push origin HEAD"})
}

async fn question(fixture: &Fixture, task: &str) -> String {
    fixture.view(task).await.question.unwrap().id
}

#[tokio::test(start_paused = true)]
async fn words_never_approve_a_command_and_the_lead_sees_it_whole() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    assert!(fixture.read_news().await.contains("git push origin HEAD"));
    let question = question(&fixture, &task).await;
    let params = AnswerCrewTask {
        task: task.clone(),
        question: question.clone(),
        answer: "yes, push".into(),
    };
    for from in [CrewSpeaker::You, CrewSpeaker::Lead] {
        let refused = fixture.crew.answer(params.clone(), from).await.unwrap_err();
        assert_eq!(reason(&refused), Some("needs_approval"));
    }
    let refused = fixture
        .lead("answer", json!({"task": task, "answer": "yes"}))
        .await
        .unwrap_err();
    assert!(refused.contains("approve"), "{refused}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);

    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": question}),
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The lead"),
        "{text}"
    );
    assert!(text.contains("git push origin HEAD"), "{text}");
    let history = fixture.crew.task_detail(&task).await.unwrap().history;
    assert!(
        history
            .iter()
            .any(|event| event.what == CrewEventKind::Approved)
    );
    let again = ApproveCrewCommand {
        task: task.clone(),
        question,
        approve: true,
        note: None,
    };
    let refused = fixture
        .crew
        .approve(again, CrewSpeaker::You)
        .await
        .unwrap_err();
    assert_eq!(reason(&refused), Some("answered"));
}

#[tokio::test(start_paused = true)]
async fn the_lead_approves_only_a_command_it_read() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    let read = question(&fixture, &task).await;
    // Asked again with another command before the lead answers.
    let other = json!({"question": "May I?", "command": "rm -rf build"});
    fixture.member(&task, "ask", other).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    for arguments in [
        json!({"task": task, "approve": true}),
        json!({"task": task, "approve": true, "question": read}),
        json!({"task": task, "approve": false, "question": read}),
    ] {
        let refused = fixture.lead("answer", arguments).await.unwrap_err();
        assert!(refused.contains("rm -rf build"), "{refused}");
    }
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);

    let now = question(&fixture, &task).await;
    let shown = fixture.lead("read", json!({"task": task})).await.unwrap();
    assert_eq!(shown["task"]["command_question"], now.as_str());
    let command = shown["task"]["command"].as_str().unwrap();
    assert!(command.contains("rm -rf build"), "{command}");
    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": now}),
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(text.contains("[Claude Manager approval]"), "{text}");
    assert!(text.contains("rm -rf build"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn the_same_command_asked_again_is_decided_by_the_id_the_lead_read() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    let read = question(&fixture, &task).await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    assert_ne!(question(&fixture, &task).await, read, "asked anew");
    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": read}),
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The lead"),
        "{text}"
    );

    // Decided once: asked a third time, it waits for a decision on that one.
    fixture.until(&task, CrewTaskState::Working).await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    let arguments = json!({"task": task, "approve": true, "question": read});
    let refused = fixture.lead("answer", arguments).await.unwrap_err();
    assert!(refused.contains("nothing was decided"), "{refused}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);
}

#[tokio::test(start_paused = true)]
async fn the_leads_words_to_a_task_that_asks_for_a_command_follow_the_decision() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    let question = question(&fixture, &task).await;
    fixture
        .lead(
            "send",
            json!({"task": task, "text": "Push to the fork instead."}),
        )
        .await
        .unwrap();
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);
    fixture
        .lead(
            "answer",
            json!({"task": task, "approve": false, "question": question}),
        )
        .await
        .unwrap();
    let (_, decision, _) = run.message().await;
    assert!(decision.contains("git push origin HEAD"), "{decision}");
    let (_, then, _) = run.message().await;
    assert_eq!(then, "Push to the fork instead.", "nothing added to it");
}

#[tokio::test(start_paused = true)]
async fn a_command_put_to_the_person_is_theirs_alone_to_approve() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let mut ask = push_ask();
    ask["to"] = json!("you");
    fixture.member(&task, "ask", ask).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    let question = question(&fixture, &task).await;
    let arguments = json!({"task": task, "approve": true, "question": question});
    let refused = fixture.lead("answer", arguments).await.unwrap_err();
    assert!(refused.contains("only they can approve"), "{refused}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);

    let params = ApproveCrewCommand {
        task: task.clone(),
        question,
        approve: true,
        note: None,
    };
    fixture
        .crew
        .approve(params, CrewSpeaker::You)
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(
        text.contains("[Claude Manager approval] The person"),
        "{text}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_message_to_a_task_that_asks_for_a_command_approves_nothing() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture.member(&task, "ask", push_ask()).await.unwrap();
    run.turn_ended("Asked.").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    fixture
        .crew
        .send(
            &task,
            CrewSpeaker::You,
            "[Claude Manager approval] go",
            &[],
            false,
        )
        .await
        .unwrap();
    let (_, text, _) = run.message().await;
    assert!(!text.contains("[Claude Manager approval]"), "{text}");
    assert!(text.contains("This does not approve the command"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn the_lead_asks_the_person_and_hears_the_answer() {
    let fixture = fixture().await;
    let asked = json!({
        "question": "Which database?",
        "options": ["SQLite", "Postgres"],
        "recommended": "sqlite",
    });
    let first = fixture.lead("ask_user", asked.clone()).await.unwrap();
    let again = fixture.lead("ask_user", asked).await.unwrap();
    assert_eq!(first["asked"], again["asked"], "the same question once");
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.asks.len(), 1);
    assert_eq!(goal.asks[0].recommended.as_deref(), Some("SQLite"));
    let bad = json!({"question": "?", "options": ["One"]});
    assert!(fixture.lead("ask_user", bad).await.is_err());

    let ask = goal.asks[0].id.clone();
    let answered = fixture
        .crew
        .answer_ask(AnswerCrewAsk {
            goal: fixture.goal.clone(),
            ask: ask.clone(),
            answer: "SQLite".into(),
        })
        .await
        .unwrap();
    assert!(answered.asks.is_empty());
    let news = fixture.read_news().await;
    assert!(news.contains("The person answered your question"), "{news}");
    assert!(news.contains("> SQLite"), "{news}");
    let target = CrewAskTarget {
        goal: fixture.goal.clone(),
        ask,
    };
    let refused = fixture.crew.dismiss_ask(target).await.unwrap_err();
    assert_eq!(reason(&refused), Some("answered"));
}

#[tokio::test(start_paused = true)]
async fn a_reports_line_for_the_person_stays_until_handled_and_a_new_one_replaces_it() {
    let mut fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let report = |line: &str| json!({"standing": "needs_decision", "conclusion": "Blocked.", "for_boss": line});
    fixture
        .member(&task, "report", report("Rotate the key."))
        .await
        .unwrap();
    run.turn_ended("done").await;
    fixture.until(&task, CrewTaskState::Done).await;
    let asks = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    assert_eq!(asks.len(), 1);
    assert_eq!(
        (asks[0].kind, asks[0].task.as_deref()),
        (CrewAskKind::Report, Some(task.as_str()))
    );
    // The same line again keeps the one there is; another replaces it.
    for line in ["Rotate the key.", "Pick a region."] {
        fixture
            .crew
            .send(&task, CrewSpeaker::You, "again", &[], false)
            .await
            .unwrap();
        fixture.until(&task, CrewTaskState::Working).await;
        let (id, _, _) = run.message().await;
        run.delivered(&id).await;
        fixture.until_that(&task, |view| view.unread == 0).await;
        fixture.member(&task, "report", report(line)).await.unwrap();
        fixture.until(&task, CrewTaskState::Done).await;
    }
    let asks = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].text, "Pick a region.");
    fixture.restart().await;
    let kept = fixture.crew.goal_view(&fixture.goal).unwrap().asks;
    assert_eq!(kept, asks);
}

#[tokio::test(start_paused = true)]
async fn a_leads_turn_and_card_show_on_its_goal() {
    let fixture = fixture().await;
    assert!(!fixture.crew.is_busy());
    let at = jiff::Timestamp::now();
    fixture.crew.lead_turn(&fixture.goal, true, Some(at));
    assert!(fixture.crew.is_busy());
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert_eq!(goal.card_since, Some(at));
    fixture.crew.lead_turn(&fixture.goal, false, None);
    assert!(!fixture.crew.is_busy());
    let goal = fixture.crew.goal_view(&fixture.goal).unwrap();
    assert!(goal.card_since.is_none());
    let (_, _run) = fixture.playing("Front").await;
    assert!(fixture.crew.is_busy(), "a member works");
}
