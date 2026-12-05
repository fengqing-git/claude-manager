//! Waits against what happens meanwhile: the task being closed, or the daemon closing.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewClosedHow, CrewTaskState, CrewWatchState};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::tests::{held, shared, waits, worktree};
use crate::crew::actions::By;
use crate::crew::engine::End;
use crate::crew::tests::fixture;

#[tokio::test(start_paused = true)]
async fn what_a_task_waits_for_does_not_stop_it_being_closed() {
    let fixture = shared().await;
    let (task, run) = fixture.playing("Front").await;
    let folder = worktree(&fixture, &task);
    fixture
        .member(&task, "wait", json!({"file": "out/done"}))
        .await
        .unwrap();
    run.turn_ended("Waiting.").await;
    held(&fixture, &task).await;
    run.end(End::Stopped);
    let gate = fixture.places.close_gate();
    let closing = {
        let (crew, id) = (Arc::clone(&fixture.crew), task.clone());
        tokio::spawn(async move {
            crew.close_task_by(&id, CrewClosedHow::Discarded, false, By::You)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(fixture.places.cleaned.lock().unwrap().len(), 1);
    // What it waits for comes while its worktree is taken away.
    fs::create_dir_all(folder.join("out")).unwrap();
    fs::write(folder.join("out/done"), "ok").unwrap();
    fixture.crew.check_waits().await;
    gate.add_permits(1);
    let closed = closing.await.unwrap().unwrap();
    assert_eq!(closed.state, CrewTaskState::Closed);
    let watch = &waits(&fixture, &task).await[0];
    assert_eq!(watch.state, CrewWatchState::Cancelled);
}

#[tokio::test]
async fn a_watch_that_ends_as_the_daemon_closes_is_still_told_of() {
    let fixture = fixture().await;
    fixture
        .lead("watch", json!({"after_minutes": 1}))
        .await
        .unwrap();
    let later = Timestamp::now() + SignedDuration::from_hours(1);
    // Dropped, as the checking loop is when the daemon closes, while the watch is kept ended.
    let mut checking = Box::pin(fixture.crew.check_waits_at(later));
    while futures::poll!(&mut checking).is_pending() {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let watches = fixture.crew.watches(&fixture.project).await.unwrap();
        if watches[0].state != CrewWatchState::Pending {
            break;
        }
    }
    drop(checking);
    for _ in 0..1000 {
        if fixture.news().contains("happened") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("no news of the watch: {}", fixture.news());
}
