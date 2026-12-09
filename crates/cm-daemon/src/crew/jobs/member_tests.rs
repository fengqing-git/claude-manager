#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::time::Duration;

use cm_platform::ProcessIdentity;
use cm_proto::CrewTaskState;
use serde_json::json;

use super::super::tests::{at_work, connection, said_sandbox};
use crate::crew::engine::{End, Output};
use crate::crew::tests::{Fixture, fixture};

/// The pid a job's command wrote to `path`.
async fn pid_in(path: &Path) -> u32 {
    for _ in 0..500 {
        if let Ok(text) = fs::read_to_string(path)
            && let Some(pid) = text.strip_suffix('\n').and_then(|pid| pid.parse().ok())
        {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("nothing in {}", path.display());
}

async fn is_gone_soon(pid: u32) -> bool {
    for _ in 0..400 {
        if ProcessIdentity::of(pid).unwrap().is_none() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    false
}

/// A task of `member` at work that started a server in the background, whose shell then ended;
/// the server's pid.
async fn left_a_server(
    fixture: &Fixture,
    member: &str,
) -> (String, crate::crew::tests::play::Played, u32) {
    let (task, run) = at_work(fixture, member).await;
    let marker = fixture.root.join(format!("{task}.pid"));
    let command = format!("sleep 30 & echo $! > '{}'", marker.display());
    fixture
        .member(&task, "job", json!({"command": command}))
        .await
        .unwrap();
    let server = pid_in(&marker).await;
    (task, run, server)
}

/// The task reported and its run ended: it is done, not at work.
async fn done(fixture: &Fixture, task: &str, run: crate::crew::tests::play::Played) {
    let report = json!({"outcome": "succeeded", "summary": "Built."});
    fixture.member(task, "report", report).await.unwrap();
    run.turn_ended("Built.").await;
    fixture.until(task, CrewTaskState::Done).await;
    run.end(End::Stopped);
}

#[tokio::test]
async fn a_member_whose_program_says_nothing_of_a_sandbox_starts_no_job() {
    let fixture = fixture().await;
    connection(&fixture, json!({"kind": "lead", "goal": fixture.goal})).await;
    let (task, run) = fixture.playing("Codex").await;
    let view = fixture.view(&task).await;
    let folder = view
        .worktree
        .unwrap_or_else(|| fixture.repo.display().to_string());
    fs::create_dir_all(folder).unwrap();
    let start = || fixture.member(&task, "job", json!({"command": "exit 0"}));
    let refused = start().await.unwrap_err();
    assert!(
        refused.contains("does not tell Claude Manager whether"),
        "{refused}"
    );

    run.say(Output::Sandboxed(false)).await;
    said_sandbox(&fixture, &task, false).await;
    let started = start().await.unwrap();
    assert_eq!(started["id"], "d1", "{started}");

    // Codex said the sandbox changed: no more jobs outside it.
    run.say(Output::Sandboxed(true)).await;
    said_sandbox(&fixture, &task, true).await;
    let refused = start().await.unwrap_err();
    assert!(refused.contains("in a sandbox"), "{refused}");
}

#[tokio::test]
async fn closing_a_task_stops_what_its_jobs_left_running() {
    let fixture = fixture().await;
    let (task, run, server) = left_a_server(&fixture, "Codex").await;
    done(&fixture, &task, run).await;
    fixture
        .lead("close", json!({"task": task, "how": "accepted"}))
        .await
        .unwrap();
    assert!(is_gone_soon(server).await, "the server its shell left");
}

#[tokio::test]
async fn deleting_a_project_stops_its_tasks_jobs() {
    let fixture = fixture().await;
    let (task, run, server) = left_a_server(&fixture, "Codex").await;
    done(&fixture, &task, run).await;
    fixture.crew.delete_project(&fixture.project).await.unwrap();
    assert!(
        is_gone_soon(server).await,
        "it ran on for a project that is gone"
    );
}

#[tokio::test]
async fn after_a_restart_the_jobs_of_closed_tasks_are_stopped() {
    let fixture = fixture().await;
    let (closed, _run, left) = left_a_server(&fixture, "Codex").await;
    let (open, _other, kept) = left_a_server(&fixture, "Codex").await;
    // As a daemon that ended before it could stop them would leave it.
    fixture
        .crew
        .edit(&closed, |task| task.state = CrewTaskState::Closed);
    fixture.crew.stop_jobs_of_closed_tasks().await;
    assert!(is_gone_soon(left).await);
    assert!(
        ProcessIdentity::of(kept).unwrap().is_some(),
        "its task is open"
    );
    fixture.crew.stop_task_jobs(&open).await;
    assert!(is_gone_soon(kept).await);
}
