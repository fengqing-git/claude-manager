//! What 駕駛員 says to a task that does not work, or that asks: kept for when it goes on, and
//! never a turn of its own.

use cm_proto::CrewTaskState;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Fixture, fixture};
use crate::crew::engine::{End, Start};

/// A task of `member` that is done, its run ended.
async fn done(fixture: &Fixture, member: &str) -> String {
    let (task, run) = fixture.playing(member).await;
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    task
}

#[tokio::test(start_paused = true)]
async fn a_message_left_for_a_task_that_does_not_work_waits_until_it_goes_on() {
    let fixture = fixture().await;
    let task = done(&fixture, "Front").await;
    let left = fixture
        .lead(
            "send",
            json!({"task": task, "text": "Also the docs.", "wake": false}),
        )
        .await
        .unwrap();
    assert_eq!(left["sent"], "kept", "{left}");
    let view = fixture.view(&task).await;
    assert_eq!((view.state, view.unread), (CrewTaskState::Done, 1));
    assert!(fixture.engines.is_idle().await, "nothing starts for it");
    let interrupting = json!({"task": task, "text": "x", "wake": false, "interrupt": true});
    assert!(fixture.lead("send", interrupting).await.is_err());

    // It holds nothing up, and outlives the closing.
    fixture
        .lead("close", json!({"task": task, "how": "kept"}))
        .await
        .unwrap();
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
    let again = fixture
        .lead(
            "send",
            json!({"task": task, "text": "And the tests.", "wake": false}),
        )
        .await
        .unwrap();
    assert_eq!(again["sent"], "kept", "{again}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
    assert!(fixture.engines.is_idle().await);

    fixture
        .lead("send", json!({"task": task, "text": "Go on."}))
        .await
        .unwrap();
    let mut run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { message, .. } => {
            assert_eq!(message.as_ref().unwrap().text, "Also the docs.");
        }
        fresh @ Start::Fresh { .. } => panic!("{fresh:?}"),
    }
    run.started("s-2").await;
    assert_eq!(run.message().await.1, "And the tests.");
    assert_eq!(run.message().await.1, "Go on.");
    fixture.until(&task, CrewTaskState::Working).await;
}

#[tokio::test(start_paused = true)]
async fn what_was_left_outlives_a_restart_and_still_holds_nothing_up() {
    let mut fixture = fixture().await;
    let task = done(&fixture, "Front").await;
    let left = json!({"task": task, "text": "Also the docs.", "wake": false});
    fixture.lead("send", left).await.unwrap();
    fixture.restart().await;
    let view = fixture.view(&task).await;
    assert_eq!((view.state, view.unread), (CrewTaskState::Done, 1));
    let merged = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    assert!(fixture.engines.is_idle().await);
}

#[tokio::test(start_paused = true)]
async fn a_message_left_while_a_task_is_merged_does_not_keep_it_open() {
    let fixture = fixture().await;
    let task = done(&fixture, "Codex").await;
    let gate = fixture.places.close_gate();
    let crew = std::sync::Arc::clone(&fixture.crew);
    let (goal, merged) = (fixture.goal.clone(), json!({"tasks": [task]}));
    let merging = tokio::spawn(async move { crew.call_lead_tool(&goal, "merge", merged).await });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    fixture
        .lead(
            "send",
            json!({"task": task, "text": "For later.", "wake": false}),
        )
        .await
        .unwrap();
    gate.add_permits(1);
    let merged = merging.await.unwrap().unwrap();
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
    assert!(fixture.engines.is_idle().await);
}

#[tokio::test(start_paused = true)]
async fn the_leads_words_to_a_task_that_asks_come_after_the_answer() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(&task, "ask", json!({"question": "Which port?"}))
        .await
        .unwrap();
    run.turn_ended("asked").await;
    let asked = fixture.until(&task, CrewTaskState::Asking).await;
    let sent = fixture
        .lead(
            "send",
            json!({"task": task, "text": "Use the staging config."}),
        )
        .await
        .unwrap();
    assert_eq!(sent["sent"], "kept", "{sent}");
    assert!(sent["next"].as_str().unwrap().contains("answer"), "{sent}");
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Asking);
    assert_eq!(view.question, asked.question, "still open");
    assert!(run.is_quiet(), "nothing reaches it before the answer");

    fixture
        .lead("answer", json!({"task": task, "answer": "8080"}))
        .await
        .unwrap();
    let (_, answer, _) = run.message().await;
    assert!(
        answer.contains("Which port?") && answer.contains("8080"),
        "{answer}"
    );
    assert_eq!(run.message().await.1, "Use the staging config.");
    fixture.until(&task, CrewTaskState::Working).await;

    // The person's words still go on with it at once.
    fixture
        .member(&task, "ask", json!({"question": "Which host?"}))
        .await
        .unwrap();
    fixture.until(&task, CrewTaskState::Asking).await;
    fixture
        .crew
        .send(
            &task,
            &crate::crew::actions::By::You,
            "Never mind.",
            &[],
            false,
        )
        .await
        .unwrap();
    let view = fixture.view(&task).await;
    assert_eq!((view.state, view.question), (CrewTaskState::Working, None));
}

#[tokio::test(start_paused = true)]
async fn a_report_made_while_it_asks_waits_for_what_was_kept_for_after_the_answer() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(&task, "ask", json!({"question": "Which port?"}))
        .await
        .unwrap();
    fixture
        .lead("send", json!({"task": task, "text": "Mind the docs."}))
        .await
        .unwrap();
    let report = json!({"outcome": "succeeded", "summary": "x"});
    let said = fixture.member(&task, "report", report).await.unwrap();
    assert!(
        said["next"].as_str().unwrap().contains("not read"),
        "{said}"
    );
    run.turn_ended("x").await;
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Asking);
    fixture
        .lead("answer", json!({"task": task, "answer": "8080"}))
        .await
        .unwrap();
    assert!(run.message().await.1.contains("8080"));
    assert_eq!(run.message().await.1, "Mind the docs.");
}

#[tokio::test(start_paused = true)]
async fn an_answer_for_a_task_that_asks_nothing_goes_to_it_as_a_message() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let answered = fixture
        .lead("answer", json!({"task": task, "answer": "Use 8080."}))
        .await
        .unwrap();
    assert_eq!(
        (&answered["answered"], &answered["as"]),
        (&json!(false), &json!("message")),
        "{answered}"
    );
    assert_eq!(run.message().await.1, "Use 8080.");
    let decided = fixture
        .lead(
            "answer",
            json!({"task": task, "approve": true, "question": "qaaaaaaaaaaaa"}),
        )
        .await
        .unwrap();
    assert_eq!(decided["answered"], false, "{decided}");
    assert!(decided.get("as").is_none());
    assert!(
        run.is_quiet(),
        "a decision with nothing to decide says nothing"
    );
}

#[tokio::test(start_paused = true)]
async fn a_late_answer_wakes_no_task_that_does_not_work() {
    let fixture = fixture().await;
    let task = done(&fixture, "Front").await;
    let answered = fixture
        .lead("answer", json!({"task": task, "answer": "Use 8080."}))
        .await
        .unwrap();
    assert_eq!(
        (&answered["as"], &answered["sent"]),
        (&json!("message"), &json!("kept")),
        "{answered}"
    );
    let view = fixture.view(&task).await;
    assert_eq!((view.state, view.unread), (CrewTaskState::Done, 1));
    assert!(fixture.engines.is_idle().await, "nothing starts for it");

    fixture
        .lead("close", json!({"task": task, "how": "kept"}))
        .await
        .unwrap();
    let late = fixture
        .lead("answer", json!({"task": task, "answer": "Or 8081."}))
        .await
        .unwrap();
    assert_eq!(late["sent"], "kept", "{late}");
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
    assert!(fixture.engines.is_idle().await, "it is not reopened");
}

#[tokio::test(start_paused = true)]
async fn several_tasks_close_keeping_their_worktrees() {
    let fixture = fixture().await;
    let one = done(&fixture, "Codex").await;
    let two = done(&fixture, "Codex").await;
    let closed = fixture
        .lead(
            "close",
            json!({"tasks": [one, two], "how": "kept", "keep_worktree": true}),
        )
        .await
        .unwrap();
    let results = closed["results"].as_array().unwrap();
    assert_eq!(results.len(), 2, "{closed}");
    for task in [&one, &two] {
        let view = fixture.view(task).await;
        assert_eq!(view.state, CrewTaskState::Closed);
        assert!(view.closed.unwrap().keeps_worktree, "{closed}");
    }
    assert!(fixture.places.cleaned.lock().unwrap().is_empty());

    let three = done(&fixture, "Codex").await;
    let discarding = json!({"tasks": [three], "how": "discarded", "keep_worktree": true});
    assert!(fixture.lead("close", discarding).await.is_err());
}
