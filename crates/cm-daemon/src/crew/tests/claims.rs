//! What comes for a task while it is held to be merged, when it is then not closed.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewMergeResult, CrewTaskState};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;
use crate::crew::actions::By;
use crate::crew::engine::{End, Start};
use crate::crew::git::Merged;

#[tokio::test(start_paused = true)]
async fn a_message_that_comes_while_a_merge_conflicts_is_gone_on_with() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    let report = json!({"outcome": "succeeded", "summary": "x"});
    fixture.member(&task, "report", report).await.unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    let conflict = Ok(Merged::Conflict(vec!["a.rs".into()]));
    fixture.places.merges.lock().unwrap().push(conflict);
    let gate = fixture.places.close_gate();
    let merging = {
        let (crew, id) = (Arc::clone(&fixture.crew), task.clone());
        tokio::spawn(async move { crew.merge_tasks_by(&[id], By::You).await })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    fixture
        .crew
        .send(&task, &crate::crew::actions::By::You, "Wait!", &[], false)
        .await
        .unwrap();
    gate.add_permits(1);
    let merges = merging.await.unwrap().unwrap();
    assert_eq!(merges[0].result, CrewMergeResult::Conflict);
    let next = fixture.engines.next().await;
    assert_eq!(next.spec.task, task);
    let Start::Resume {
        message: Some(message),
        ..
    } = &next.spec.start
    else {
        panic!("{:?}", next.spec.start);
    };
    assert_eq!(message.text, "Wait!");
}
