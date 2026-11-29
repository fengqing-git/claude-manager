//! A work order end to end through the tools and the scheduler, with the scripted helper
//! Linux: queued, started, reviewed, sent back into the same conversation, accepted.
#![cfg(unix)]

use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::team::testing::FakeClaude;
use crate::team::tests::{SESSION, fixture, result};

/// The next `claude` run, without hanging the suite when none starts.
async fn next(claudes: &mut UnboundedReceiver<FakeClaude>) -> FakeClaude {
    tokio::time::timeout(Duration::from_secs(20), claudes.recv())
        .await
        .expect("a run starts")
        .expect("the fake Linux is there")
}

/// The whole round: tasks queue, the scheduler starts what may start, a finished one waits
/// for review, a sent-back one continues its helper's conversation, and accepting it lets
/// the task that depended on it start.
#[tokio::test]
async fn a_queued_task_is_reviewed_sent_back_to_the_same_conversation_and_accepted() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (created, is_error) = fixture
        .call(
            "create_tasks",
            json!({"tasks": [
                {"title": "Fix login", "task": "Fix the login test",
                    "criteria": "cargo test login passes", "eligibility": {"accounts": ["Lucky"]}},
                {"title": "Docs", "task": "Document the login fix", "depends_on": ["#1"],
                    "eligibility": {"accounts": ["Lucky"]}},
            ]}),
        )
        .await;
    assert!(!is_error, "{created}");
    assert_eq!(created["jobs"][0]["id"], "T-0001");
    assert_eq!(created["jobs"][1]["id"], "T-0002");
    let first = created["jobs"][0]["job"].as_str().unwrap().to_owned();
    let second = created["jobs"][1]["job"].as_str().unwrap().to_owned();

    let mut claude = next(&mut fixture.claudes).await;
    let input = claude.read_input().await;
    assert!(input.contains("Fix the login test"), "{input}");
    assert!(input.contains("cargo test login passes"), "{input}");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1"}))
        .await;
    claude
        .say(result("## What I did\nFixed the login test.", false))
        .await;
    claude.exit(0).await;
    let reviewed = fixture.waited(&first).await;
    assert_eq!(reviewed["state"], "review", "{reviewed}");
    assert!(
        reviewed["report"]
            .as_str()
            .unwrap()
            .contains("Fixed the login test.")
    );
    let (listed, _) = fixture
        .call("list_tasks", json!({"states": ["queued"]}))
        .await;
    assert_eq!(listed["tasks"][0]["id"], "T-0002");
    assert_eq!(
        listed["tasks"][0]["waiting"],
        "waits for T-0001 to be accepted"
    );

    let feedback = "`cargo test login` fails:\nexpected 200, got 500";
    let (sent, is_error) = fixture
        .call("send_back", json!({"job": "T-0001", "feedback": feedback}))
        .await;
    assert!(!is_error, "{sent}");
    assert_eq!(sent["round"], 1);
    let mut again = next(&mut fixture.claudes).await;
    assert_eq!(
        again.option("--resume"),
        Some(SESSION),
        "the same conversation"
    );
    assert_eq!(again.cwd, claude.cwd, "the same worktree");
    let input = again.read_input().await;
    assert!(
        input.starts_with("[Changes requested by the main account"),
        "{input}"
    );
    assert!(input.contains("> expected 200, got 500"), "{input}");
    again
        .say(result("## What I did\nFixed the status code.", false))
        .await;
    again.exit(0).await;
    assert_eq!(fixture.waited(&first).await["state"], "review");

    let (accepted, is_error) = fixture
        .call(
            "accept",
            json!({"job": "T-0001", "note": "Merged; cargo test passes."}),
        )
        .await;
    assert!(!is_error, "{accepted}");
    assert_eq!(accepted["state"], "done");
    let mut docs = next(&mut fixture.claudes).await;
    assert_eq!(
        docs.option("--resume"),
        None,
        "a new task, a new conversation"
    );
    assert!(docs.read_input().await.contains("Document the login fix"));
    fixture
        .until(&second, |job| job.state != cm_proto::TeamJobState::Queued)
        .await;

    let (history, is_error) = fixture.call("history", json!({"job": "T-0001"})).await;
    assert!(!is_error, "{history}");
    assert_eq!(history["criteria"], "cargo test login passes");
    let kinds: Vec<(&str, &str)> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let detail = entry["cause"]
                .as_str()
                .or_else(|| entry["verdict"].as_str())
                .unwrap_or("");
            (entry["kind"].as_str().unwrap(), detail)
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("created", ""),
            ("run", "task"),
            ("review", "sent_back"),
            ("run", "fix"),
            ("review", "accepted"),
        ]
    );
    let entries = history["entries"].as_array().unwrap();
    assert_eq!(entries[2]["text"], feedback);
    assert_eq!(entries[3]["answers"], 1);
    assert_eq!(entries[4]["text"], "Merged; cargo test passes.");
    assert!(
        entries[1]["report"]
            .as_str()
            .unwrap()
            .contains("Fixed the login test.")
    );
}
