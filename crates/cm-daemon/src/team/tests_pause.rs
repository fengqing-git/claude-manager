//! Pausing a helper whose conversation has not started, or that ends with a sign-in or
//! organization line when interrupted, and the permissions a helper's run gets for when its
//! organization turns bypassPermissions off.

use std::time::Duration;

use cm_proto::Signal;
use serde_json::{Value, json};

use super::{SESSION, fixture};

fn init() -> Value {
    json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1"})
}

#[tokio::test]
async fn a_pause_waits_for_the_conversation_to_start_before_interrupting() {
    let mut fixture = fixture().await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    let mut claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(claude.read_input().await, "Fix the login test");
    fixture
        .until(&job, |job| job.state == cm_proto::TeamJobState::Working)
        .await;
    let (answer, is_error) = fixture.call("pause", json!({"job": job})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "pausing");
    assert!(
        tokio::time::timeout(Duration::from_millis(200), claude.signal())
            .await
            .is_err(),
        "still signing in: an interrupt now would leave nothing to go on from"
    );
    claude.say(init()).await;
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude
        .say(json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "session_id": SESSION}))
        .await;
    claude.exit(0).await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "paused", "{snapshot}");
}

#[tokio::test]
async fn an_organization_line_printed_while_interrupted_does_not_end_the_pause() {
    for (is_error, code) in [(false, 1), (true, 1), (false, 0)] {
        let mut fixture = fixture().await;
        let (job, mut claude) = fixture.started(json!({})).await;
        let (answer, is_error_answer) = fixture.call("pause", json!({"job": job})).await;
        assert!(!is_error_answer, "{answer}");
        assert_eq!(claude.signal().await, Some(Signal::Int));
        claude
            .say(
                json!({"type": "result", "subtype": "success", "is_error": is_error,
                "result": "Unable to verify organization for the current authentication token",
                "session_id": SESSION}),
            )
            .await;
        claude.exit(code).await;
        let snapshot = fixture.waited(&job).await;
        assert_eq!(snapshot["state"], "paused", "{is_error} {code}: {snapshot}");
        assert!(snapshot.get("report").is_none(), "{snapshot}");
    }
}

#[tokio::test]
async fn a_report_that_came_before_the_pause_still_counts() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .say(
            json!({"type": "result", "subtype": "success", "is_error": false,
            "result": "## What I did\nFixed it", "session_id": SESSION}),
        )
        .await;
    let (answer, is_error) = fixture.call("pause", json!({"job": job})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(0).await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "review", "{snapshot}");
}

#[tokio::test]
async fn a_helper_may_edit_and_commit_in_its_worktree_without_bypass() {
    let mut fixture = fixture().await;
    let (_job, claude) = fixture.started(json!({})).await;
    let settings = claude
        .args
        .iter()
        .find_map(|arg| arg.strip_prefix("--settings="))
        .expect("the run's own settings");
    let settings: Value = serde_json::from_str(settings).unwrap();
    let worktree = claude.cwd.display().to_string();
    assert_eq!(settings["permissions"]["defaultMode"], "acceptEdits");
    assert_eq!(
        settings["permissions"]["allow"],
        json!([
            format!("Edit(/{worktree}/**)"),
            "Bash(git add:*)",
            "Bash(git commit:*)"
        ])
    );
    assert_eq!(
        claude.option("--permission-mode"),
        Some("bypassPermissions")
    );
}
