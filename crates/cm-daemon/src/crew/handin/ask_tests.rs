//! 駕駛員's hand-in where the project asks before landing: it waits for the person's yes.

use std::sync::Arc;

use cm_proto::{
    CrewHandInState, CrewInboxItem, CrewInboxKind, CrewMergeResult, CrewTaskState, MergeCrewTasks,
    UpdateCrewProject,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::engine::{End, Input, Start};
use crate::crew::handin::tests::{queueing, until_hand_in};
use crate::crew::tests::Fixture;
use crate::crew::tests::play::Played;

/// Notes that it ran, and takes the task.
const TAKES: &str = r#"printf '%s' "$CM_TASK_ID" > "$CM_PROJECT_DIR/handed"; echo '{"id":"mq-1"}'"#;

async fn asking_first() -> Fixture {
    let fixture = queueing(TAKES, None).await;
    fixture
        .crew
        .update_project(UpdateCrewProject {
            project: fixture.project.clone(),
            ask_before_landing: Some(true),
            ..UpdateCrewProject::default()
        })
        .await
        .unwrap();
    fixture
}

/// A task of Front that reported done.
async fn done(fixture: &Fixture) -> (String, Played) {
    let (task, run) = fixture.playing("Front").await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&task, CrewTaskState::Done).await;
    (task, run)
}

async fn lead_merges(fixture: &Fixture, task: &str) -> Value {
    let answer = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    answer["results"][0].clone()
}

async fn asked(fixture: &Fixture) -> Vec<CrewInboxItem> {
    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
    let items = inbox.items.into_iter();
    items
        .filter(|item| item.kind == CrewInboxKind::HandIn)
        .collect()
}

/// The person's merge, as the app and phones make it; the run it stops ends.
async fn person_merges(fixture: &Fixture, task: &str, mut run: Played) -> CrewMergeResult {
    let crew = Arc::clone(&fixture.crew);
    let tasks = vec![task.to_owned()];
    let merging = tokio::spawn(crate::crew::asker::asking(
        crate::crew::asker::Asker::Person,
        async move { crate::crew::person::merge_tasks(&crew, MergeCrewTasks { tasks }).await },
    ));
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    merging.await.unwrap().unwrap()[0].result
}

#[tokio::test]
async fn the_leads_hand_in_waits_for_the_person_who_sees_the_command() {
    let fixture = asking_first().await;
    let (task, run) = done(&fixture).await;

    let answer = lead_merges(&fixture, &task).await;
    assert_eq!(answer["result"], "refused", "{answer}");
    let reason = answer["reason"].as_str().unwrap();
    assert!(reason.contains("asks before handing in"), "{answer}");
    assert!(!fixture.repo.join("handed").exists(), "nothing ran");
    assert_eq!(fixture.view(&task).await.hand_in, None);
    let items = asked(&fixture).await;
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0].task.as_deref(), Some(task.as_str()));
    assert_eq!(items[0].detail.as_deref(), Some(TAKES));
    assert_eq!(items[0].key, format!("hand_in:{task}"));

    // Asked again, it is the same ask.
    assert_eq!(lead_merges(&fixture, &task).await["result"], "refused");
    assert_eq!(asked(&fixture).await, items);
    assert!(!fixture.repo.join("handed").exists());

    assert_eq!(
        person_merges(&fixture, &task, run).await,
        CrewMergeResult::HandedIn
    );
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    let handed = std::fs::read_to_string(fixture.repo.join("handed")).unwrap();
    assert_eq!(handed, task);
    assert_eq!(asked(&fixture).await, Vec::new());
}

#[tokio::test]
async fn the_persons_own_merge_hands_in_at_once_and_a_project_that_does_not_ask_too() {
    let fixture = asking_first().await;
    let (task, run) = done(&fixture).await;
    assert_eq!(
        person_merges(&fixture, &task, run).await,
        CrewMergeResult::HandedIn
    );
    until_hand_in(&fixture, &task, CrewHandInState::Queued).await;
    assert_eq!(asked(&fixture).await, Vec::new());

    // Without asking first, 駕駛員's merge hands in as it did.
    let fixture = queueing(TAKES, None).await;
    let (task, mut run) = done(&fixture).await;
    let crew = Arc::clone(&fixture.crew);
    let (goal, id) = (fixture.goal.clone(), task.clone());
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
            .await
    });
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let answer = merging.await.unwrap().unwrap();
    assert_eq!(answer["results"][0]["result"], "handed_in", "{answer}");
    assert_eq!(asked(&fixture).await, Vec::new());
}

#[tokio::test]
async fn an_ask_outlives_the_daemon_and_ends_when_the_task_goes_on() {
    let mut fixture = asking_first().await;
    let (task, mut run) = done(&fixture).await;
    assert_eq!(lead_merges(&fixture, &task).await["result"], "refused");
    let before = asked(&fixture).await;
    assert_eq!(before.len(), 1);

    let crew = Arc::clone(&fixture.crew);
    let closing = tokio::spawn(async move { crew.shutdown().await });
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    closing.await.unwrap();
    fixture.restart().await;
    assert_eq!(
        asked(&fixture).await,
        before,
        "it still waits after a restart"
    );

    // 駕駛員 sends it more: what it was asked about is not what it will hand in.
    fixture
        .lead("send", json!({"task": task, "text": "One more thing."}))
        .await
        .unwrap();
    assert_eq!(asked(&fixture).await, Vec::new());
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    run.started("s-1").await;
    if let Start::Resume {
        message: Some(message),
        ..
    } = &run.spec.start
    {
        run.delivered(&message.id).await;
    }
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "y"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(asked(&fixture).await, Vec::new(), "the old ask is over");
    assert!(!fixture.repo.join("handed").exists());
}
