//! Tasks as children of their main account's conversation, end to end with a scripted helper
//! account: adoption, notifications as runs end, the helper's `task` tools and the leader's
//! `message_task`.
#![cfg(unix)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_proto::{
    DeleteTeamJobs, Event, TeamJobItem, TeamJobState, TeamNotificationKind, TeamSpeaker,
    TeamTranscriptQuery,
};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::mcp::{GuestPipe, ToGuest};
use crate::team::Team;
use crate::team::tests::{Fixture, SESSION, fixture, result};

const CONVERSATION: &str = "0b5c7d2e-2222-4a5b-9c3d-000000000009";

fn kinds(team: &Team, list: &[cm_proto::TeamNotification]) -> Vec<TeamNotificationKind> {
    let _ = team;
    list.iter().map(|notification| notification.kind).collect()
}

async fn finished(fixture: &mut Fixture) -> String {
    let (job, claude) = fixture.started(json!({})).await;
    fixture
        .team
        .adopt(&job, fixture.main, CONVERSATION)
        .await
        .unwrap();
    claude
        .say(result("## What I did\nFixed the reader", false))
        .await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    job
}

async fn transcript_items(team: &Team, job: &str) -> Vec<TeamJobItem> {
    team.transcript(TeamTranscriptQuery {
        job: job.to_owned(),
        after: None,
        before: None,
        limit: None,
    })
    .await
    .unwrap()
    .events
    .into_iter()
    .map(|event| event.item)
    .collect()
}

#[tokio::test]
async fn a_task_belongs_to_the_first_conversation_that_names_it() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    assert!(
        fixture
            .team
            .adopt(&job, fixture.main, "bad id!")
            .await
            .is_err()
    );
    assert!(
        fixture
            .team
            .adopt(&job, fixture.helper, CONVERSATION)
            .await
            .is_err(),
        "only the task's own main account"
    );
    let adopted = fixture
        .team
        .adopt(&job, fixture.main, CONVERSATION)
        .await
        .unwrap();
    assert_eq!(adopted.conversation.as_deref(), Some(CONVERSATION));
    let again = fixture
        .team
        .adopt(&job, fixture.main, "another-one")
        .await
        .unwrap();
    assert_eq!(
        again.conversation.as_deref(),
        Some(CONVERSATION),
        "the first stays"
    );
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert_eq!(stored[0].parent_conversation.as_deref(), Some(CONVERSATION));
}

#[tokio::test]
async fn a_finished_task_tells_its_conversation_until_the_app_delivers_it() {
    let mut fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let job = finished(&mut fixture).await;
    let waiting = fixture.team.notifications().await;
    assert_eq!(
        kinds(&fixture.team, &waiting),
        [TeamNotificationKind::Finished]
    );
    assert_eq!(waiting[0].job, job);
    assert_eq!(waiting[0].conversation.as_deref(), Some(CONVERSATION));
    assert_eq!(waiting[0].helper, "Lucky");
    assert!(waiting[0].text.starts_with("## What I did"));
    let mut told = false;
    while let Ok(event) = events.try_recv() {
        if let Event::TeamNotifications(list) = event {
            told |= list.iter().any(|notification| notification.job == job);
        }
    }
    assert!(told, "the app heard of it");
    fixture.team.notified(vec![waiting[0].id]).await;
    assert!(fixture.team.notifications().await.is_empty());
}

#[tokio::test]
async fn what_the_main_account_read_with_wait_is_not_told_again() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    assert_eq!(fixture.team.notifications().await.len(), 1);
    let (answer, is_error) = fixture.call("wait", json!({"jobs": [job]})).await;
    assert!(!is_error, "{answer}");
    assert!(fixture.team.notifications().await.is_empty());
}

#[tokio::test]
async fn the_helper_writes_to_its_main_account_within_limits() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    let server = claude.tools.clone().expect("the run gets its task server");
    assert!(server.starts_with(&format!("builtin:task/{job}/")));
    assert_eq!(
        fixture
            .team
            .admits_task_server(fixture.helper, &server)
            .unwrap(),
        job
    );
    assert!(
        fixture
            .team
            .admits_task_server(fixture.main, &server)
            .is_err(),
        "only the helper"
    );
    let forged = format!("builtin:task/{job}/k000000000000");
    assert!(
        fixture
            .team
            .admits_task_server(fixture.helper, &forged)
            .is_err()
    );

    fixture
        .team
        .message_main_account(&job, "Please hand me the docs too")
        .await
        .unwrap();
    let waiting = fixture.team.notifications().await;
    assert_eq!(
        kinds(&fixture.team, &waiting),
        [TeamNotificationKind::Message]
    );
    assert_eq!(waiting[0].text, "Please hand me the docs too");
    assert!(transcript_items(&fixture.team, &job).await.iter().any(|item| matches!(item,
        TeamJobItem::Message { from: TeamSpeaker::Helper, text, .. } if text == "Please hand me the docs too")));
    assert!(fixture.team.message_main_account(&job, "  ").await.is_err());
    for n in 0..9 {
        fixture
            .team
            .message_main_account(&job, &format!("note {n}"))
            .await
            .unwrap();
    }
    let limited = fixture
        .team
        .message_main_account(&job, "one too many")
        .await;
    assert!(limited.unwrap_err().contains("at most 10 messages"));

    claude.say(result("## Done", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert!(
        fixture
            .team
            .admits_task_server(fixture.helper, &server)
            .is_err(),
        "closed with the run"
    );
    let left = fixture.team.notifications().await;
    assert_eq!(
        left.iter()
            .filter(|notification| notification.kind == TeamNotificationKind::Message)
            .count(),
        10
    );
    assert_eq!(
        left.last().map(|notification| notification.kind),
        Some(TeamNotificationKind::Finished)
    );
}

/// An MCP client on the task's server: one request in, one answer out.
async fn ask(
    input: &mpsc::Sender<Bytes>,
    output: &mut mpsc::Receiver<ToGuest>,
    request: Value,
) -> Value {
    input
        .send(Bytes::from(format!("{request}\n")))
        .await
        .unwrap();
    let mut line = Vec::new();
    loop {
        let Some(ToGuest::Data(bytes)) = output.recv().await else {
            panic!("the server closed");
        };
        line.extend_from_slice(&bytes);
        if line.ends_with(b"\n") {
            return serde_json::from_slice(&line).unwrap();
        }
    }
}

#[tokio::test]
async fn the_task_server_offers_its_tools_and_a_message_reaches_the_conversation() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    let (to_server, from_client) = mpsc::channel(8);
    let (to_client, mut answers) = mpsc::channel(8);
    let cancel = CancellationToken::new();
    let serving = tokio::spawn(crate::team::serve_task(
        Arc::clone(&fixture.team),
        job.clone(),
        fixture.team.task_token(&job),
        GuestPipe {
            input: to_client,
            output: from_client,
        },
        cancel.clone(),
    ));
    let hello = ask(&to_server, &mut answers, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "2"}}})).await;
    assert!(
        hello["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("message_main_account")
    );
    let listed = ask(
        &to_server,
        &mut answers,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    )
    .await;
    let names: Vec<&str> = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["ask", "message_main_account"]);
    let called = ask(&to_server, &mut answers, json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "message_main_account", "arguments": {"text": "Blocked: which API version?"}}})).await;
    assert_eq!(called["result"]["isError"], false, "{called}");
    assert_eq!(
        fixture.team.notifications().await[0].text,
        "Blocked: which API version?"
    );
    cancel.cancel();
    let _ = tokio::time::timeout(Duration::from_secs(5), serving).await;
}

#[tokio::test]
async fn the_main_account_messages_a_working_helper_and_a_finished_task_goes_on() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let (answer, is_error) = fixture
        .call(
            "message_task",
            json!({"job": job, "text": "Use the v2 API"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["delivery"], "the helper reads it at its next step");
    let written = claude.read_message().await.unwrap();
    let text = written["message"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("[Message from the main account that handed you this task]"));
    assert!(text.ends_with("Use the v2 API"));
    assert!(
        transcript_items(&fixture.team, &job)
            .await
            .iter()
            .any(|item| matches!(item,
        TeamJobItem::Message { from: TeamSpeaker::Leader, text, .. } if text == "Use the v2 API"))
    );
    claude.say(result("## Done", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;

    let (answer, is_error) = fixture
        .call("message_task", json!({"job": job, "text": "Now the docs"}))
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["delivery"], "the task continues with it now");
    let mut next = fixture.claudes.recv().await.unwrap();
    assert_eq!(next.option("--resume"), Some(SESSION));
    assert!(next.read_input().await.ends_with("Now the docs"));
    let (refused, is_error) = fixture
        .call("message_task", json!({"job": "t0000", "text": "x"}))
        .await;
    assert!(is_error, "{refused}");
}

#[tokio::test]
async fn deleting_a_task_takes_its_notifications() {
    let mut fixture = fixture().await;
    let job = finished(&mut fixture).await;
    assert_eq!(fixture.team.notifications().await.len(), 1);
    fixture
        .team
        .delete(DeleteTeamJobs {
            jobs: vec![job],
            cancel: false,
            clean: false,
            force: false,
        })
        .await
        .unwrap();
    assert!(fixture.team.notifications().await.is_empty());
    let rows = fixture
        .store
        .call(|store| store.list_team_notifications())
        .await
        .unwrap();
    assert!(rows.is_empty());
}
