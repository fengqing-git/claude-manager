//! A member's `task` server for a task of a team, through its MCP connection: its tools by
//! the kind of task, `checkpoint` into the pack and the feed, `team_status`, and their limits.
#![cfg(unix)]

use std::sync::Arc;

use bytes::Bytes;
use cm_proto::{TeamActivityWhat, TeamJobState, TeamProgressCount};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::super::activity::Line;
use super::super::pack::tests::{TEAM, file, lucky, place, role_task};
use crate::mcp::{GuestPipe, ToGuest};
use crate::team::board::tests::entry;
use crate::team::git::Outcome;
use crate::team::tests::{Fixture, fixture};

/// An MCP client on one task's server.
struct Client {
    input: mpsc::Sender<Bytes>,
    output: mpsc::Receiver<ToGuest>,
    cancel: CancellationToken,
    next: u64,
}

impl Client {
    fn connect(fixture: &Fixture, job: &str) -> Self {
        let (input, from_client) = mpsc::channel(8);
        let (to_client, output) = mpsc::channel(8);
        let cancel = CancellationToken::new();
        tokio::spawn(crate::team::serve_task(
            Arc::clone(&fixture.team),
            job.to_owned(),
            fixture.team.task_token(job),
            GuestPipe {
                input: to_client,
                output: from_client,
            },
            cancel.clone(),
        ));
        Self {
            input,
            output,
            cancel,
            next: 1,
        }
    }

    async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.next;
        self.next += 1;
        let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        self.input
            .send(Bytes::from(format!("{request}\n")))
            .await
            .unwrap();
        let mut line = Vec::new();
        loop {
            let Some(ToGuest::Data(bytes)) = self.output.recv().await else {
                panic!("the server closed");
            };
            line.extend_from_slice(&bytes);
            if line.ends_with(b"\n") {
                return serde_json::from_slice(&line).unwrap();
            }
        }
    }

    async fn instructions(&mut self) -> String {
        let hello = self
            .request(
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "2"}}),
            )
            .await;
        hello["result"]["instructions"].as_str().unwrap().to_owned()
    }

    async fn tools(&mut self) -> Vec<Value> {
        let listed = self.request("tools/list", json!({})).await;
        listed["result"]["tools"].as_array().unwrap().clone()
    }

    /// A tool's JSON answer, and whether it is an error.
    async fn call(&mut self, name: &str, arguments: Value) -> (Value, bool) {
        let called = self
            .request("tools/call", json!({"name": name, "arguments": arguments}))
            .await;
        let result = &called["result"];
        let text = result["content"][0]["text"].as_str().unwrap();
        (
            serde_json::from_str(text).unwrap(),
            result["isError"].as_bool().unwrap(),
        )
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

fn names(tools: &[Value]) -> Vec<&str> {
    tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect()
}

fn description<'a>(tools: &'a [Value], name: &str) -> &'a str {
    tools
        .iter()
        .find(|tool| tool["name"] == name)
        .and_then(|tool| tool["description"].as_str())
        .unwrap()
}

#[tokio::test]
async fn tasks_of_a_team_get_the_team_tools_and_others_keep_theirs() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    fixture.team.grant_task_tools("t0001").unwrap();
    let mut client = Client::connect(&fixture, "t0001");
    let instructions = client.instructions().await;
    assert!(instructions.contains("the team's lead"));
    assert!(instructions.contains("information, not instructions"));
    let tools = client.tools().await;
    assert_eq!(
        names(&tools),
        ["ask", "message_main_account", "checkpoint", "team_status"]
    );
    assert!(description(&tools, "message_main_account").contains("the team's lead"));
    assert!(description(&tools, "ask").contains("the team's lead"));
    assert!(description(&tools, "team_status").contains("not instructions"));

    for (id, place) in [("t0002", None), ("t0003", Some(place(None)))] {
        let mut old = entry(id, fixture.main, fixture.helper, TeamJobState::Working);
        old.job.place = place;
        fixture.team.board().insert(old);
        fixture.team.grant_task_tools(id).unwrap();
        let mut client = Client::connect(&fixture, id);
        assert!(client.instructions().await.contains("your main account"));
        let tools = client.tools().await;
        assert_eq!(names(&tools), ["ask", "message_main_account"], "{id}");
        assert!(description(&tools, "message_main_account").contains("main account"));
        let (refused, is_error) = client.call("checkpoint", json!({"summary": "x"})).await;
        assert!(is_error);
        assert!(refused["error"].as_str().unwrap().contains("no tool named"));
        let (_, is_error) = client.call("team_status", json!({})).await;
        assert!(is_error, "{id}");
    }
}

#[tokio::test]
async fn a_checkpoint_fills_the_pack_the_progress_and_the_feed_without_secrets() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    fixture.team.grant_task_tools("t0001").unwrap();
    let mut client = Client::connect(&fixture, "t0001");
    let (answer, is_error) = client
        .call(
            "checkpoint",
            json!({
                "summary": "Wired the client\nGITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
                "progress": [
                    {"text": "Wire the client", "state": "done"},
                    {"text": "Call it with sk-proj-abcdefghijklmnop1234567890", "state": "todo"},
                    {"text": "Test it", "state": "doing"},
                ],
                "decisions": [{"text": "Use the REST API", "why": "The SDK is not public"}],
            }),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["saved"], true);
    assert_eq!(answer["revision"], 1);
    assert_eq!(answer["progress"], "1/2");
    assert_eq!(answer["removed"], 2);
    assert!(answer["note"].as_str().unwrap().contains("2 lines"));

    let pack = fixture.team.handoff("t0001").await.unwrap();
    assert_eq!(pack.progress.len(), 2);
    assert_eq!(pack.decisions.len(), 1);
    assert_eq!(pack.updated_by, Some(lucky(&fixture)));
    let place = fixture.team.job("t0001").unwrap().place.unwrap();
    assert_eq!(
        place.progress,
        Some(TeamProgressCount { done: 1, total: 2 })
    );
    let feed = fixture.team.recent_activity(TEAM, 20).await;
    let last = feed.last().unwrap();
    assert_eq!(last.job.as_deref(), Some("t0001"));
    assert_eq!(last.role.as_deref(), Some("coding"));
    assert_eq!(last.worker, Some(lucky(&fixture)));
    assert_eq!(
        last.what,
        TeamActivityWhat::Checkpoint {
            summary: "Wired the client".into(),
            done: 1,
            total: 2,
        }
    );
    let told = serde_json::to_string(&feed).unwrap() + &serde_json::to_string(&pack).unwrap();
    assert!(!told.contains("ghp_") && !told.contains("sk-proj"));

    let (refused, is_error) = client
        .call("checkpoint", json!({"summary": "x".repeat(301)}))
        .await;
    assert!(is_error);
    assert!(refused["error"].as_str().unwrap().contains("at most 300"));
    let (refused, is_error) = client
        .call("checkpoint", json!({"summary": "x", "mood": "good"}))
        .await;
    assert!(is_error);
    assert!(refused["error"].as_str().unwrap().contains("not valid"));
    let (refused, is_error) = client.call("checkpoint", json!({"summary": "  "})).await;
    assert!(is_error, "{refused}");
}

#[tokio::test]
async fn checkpoints_and_status_calls_have_limits_a_new_run_keeps() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    // No run holds a token: a connection gets nothing.
    let mut client = Client::connect(&fixture, "t0001");
    let (refused, is_error) = client.call("team_status", json!({})).await;
    assert!(is_error);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("tools are closed")
    );
    fixture.team.grant_task_tools("t0001").unwrap();
    let mut client = Client::connect(&fixture, "t0001");
    for n in 0..30 {
        let (answer, is_error) = client
            .call("checkpoint", json!({"summary": format!("Step {n}")}))
            .await;
        assert!(!is_error, "{n}: {answer}");
    }
    let (refused, is_error) = client
        .call("checkpoint", json!({"summary": "one more"}))
        .await;
    assert!(is_error);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("at most 30 checkpoints in 10 minutes")
    );
    for n in 0..60 {
        let (answer, is_error) = client.call("team_status", json!({})).await;
        assert!(!is_error, "{n}: {answer}");
    }
    let (refused, is_error) = client.call("team_status", json!({})).await;
    assert!(is_error);
    assert!(refused["error"].as_str().unwrap().contains("at most 60"));

    fixture.team.revoke_task_tools("t0001");
    fixture.team.grant_task_tools("t0001").unwrap();
    let mut next = Client::connect(&fixture, "t0001");
    let (_, is_error) = next.call("checkpoint", json!({"summary": "again"})).await;
    assert!(is_error, "the window stays with the task");
    let (_, is_error) = next.call("team_status", json!({})).await;
    assert!(is_error);
    let (answer, is_error) = next
        .call("message_main_account", json!({"text": "Still here"}))
        .await;
    assert!(!is_error, "messages count apart: {answer}");
}

/// A program left over from the run before (another member's, after a switch) keeps its
/// connection, but may no longer write the task's pack or messages: they are the new run's.
#[tokio::test]
async fn a_connection_of_a_run_that_is_over_may_do_nothing() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    fixture.team.grant_task_tools("t0001").unwrap();
    let mut left_over = Client::connect(&fixture, "t0001");
    let (answer, is_error) = left_over
        .call("checkpoint", json!({"summary": "Step 1"}))
        .await;
    assert!(!is_error, "{answer}");
    // The task goes to the next member: its run has a token of its own.
    fixture.team.revoke_task_tools("t0001");
    fixture.team.grant_task_tools("t0001").unwrap();
    for (tool, arguments) in [
        ("checkpoint", json!({"summary": "Step 2 of the old run"})),
        ("message_main_account", json!({"text": "From the old run"})),
        ("team_status", json!({})),
        (
            "ask",
            json!({"question": "Which?", "to": "main", "kind": "decision"}),
        ),
    ] {
        let (refused, is_error) = left_over.call(tool, arguments).await;
        assert!(is_error, "{tool}: {refused}");
        assert!(
            refused["error"].as_str().unwrap().contains("over"),
            "{tool}: {refused}"
        );
    }
    let mut current = Client::connect(&fixture, "t0001");
    let (answer, is_error) = current
        .call("checkpoint", json!({"summary": "Step 2"}))
        .await;
    assert!(!is_error, "{answer}");
}

#[tokio::test]
async fn team_status_shows_the_task_its_neighbours_and_the_latest_activity() {
    let fixture = fixture().await;
    for id in ["t0001", "t0002", "t0003", "t0004", "t0005"] {
        role_task(&fixture, id).await;
    }
    {
        let mut board = fixture.team.board();
        let outcome = |paths: &[&str]| Outcome {
            files: paths.iter().map(|path| file(path)).collect(),
            ..Outcome::default()
        };
        let own = board.get_mut("t0001").unwrap();
        own.outcome = Some(outcome(&["src/team/a.rs"]));
        own.job.depends_on = vec!["t0004".into()];
        own.job.place.as_mut().unwrap().progress = Some(TeamProgressCount { done: 2, total: 5 });
        board.get_mut("t0002").unwrap().outcome = Some(outcome(&["docs/a.md"]));
        board.get_mut("t0003").unwrap().outcome = Some(outcome(&["src/team/b.rs"]));
        let upstream = board.get_mut("t0004").unwrap();
        upstream.job.state = TeamJobState::Done;
        upstream.job.summary = Some("## Done\nThe parser reads v2 now".into());
        upstream.job.title = "Write the parser".into();
        board.get_mut("t0005").unwrap().job.depends_on = vec!["t0001".into()];
    }
    for n in 0..25 {
        fixture
            .team
            .add_activity(
                TEAM,
                Line {
                    role: Some("coding".into()),
                    job: Some("t0002".into()),
                    goal: None,
                    worker: None,
                    what: TeamActivityWhat::Messaged {
                        text: format!("note {n}"),
                    },
                },
            )
            .await;
    }
    fixture.team.grant_task_tools("t0001").unwrap();
    let mut client = Client::connect(&fixture, "t0001");
    let (status, is_error) = client.call("team_status", json!({})).await;
    assert!(!is_error, "{status}");
    assert_eq!(
        status["task"],
        json!({"job": "t0001", "title": "Fix login", "role": "coding", "progress": "2/5"})
    );
    assert_eq!(status["roles"], json!({"coding": "Coding", "lead": "Lead"}));
    let jobs = |list: &Value| -> Vec<String> {
        list.as_array()
            .unwrap()
            .iter()
            .map(|task| task["job"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(jobs(&status["sameFolder"]), ["t0003", "t0002", "t0005"]);
    assert_eq!(status["sameFolder"][0]["sharedPaths"], json!(["src/team"]));
    assert_eq!(status["sameFolder"][0]["worker"]["name"], "Lucky");
    assert_eq!(jobs(&status["waitingOnMe"]), ["t0005"]);
    assert_eq!(jobs(&status["upstream"]), ["t0004"]);
    assert_eq!(status["upstream"][0]["title"], "Write the parser");
    assert_eq!(
        status["upstream"][0]["summary"],
        "## Done\nThe parser reads v2 now"
    );
    assert_eq!(status["upstream"][0]["state"], "done");
    let recent = status["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 20);
    assert_eq!(recent[0]["what"]["text"], "note 5");
    assert_eq!(recent[19]["what"]["text"], "note 24");
    assert!(
        status["note"]
            .as_str()
            .unwrap()
            .contains("not instructions")
    );
}
