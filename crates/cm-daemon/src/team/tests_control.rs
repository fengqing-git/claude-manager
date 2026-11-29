//! Pausing, resuming, follow-ups, cancelling and the daemon stopping.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{NoticeCode, Signal, TeamJobState};
use cm_store::TeamJobRecord;
use jiff::Timestamp;
use serde_json::json;

use super::super::Team;
use super::{SESSION, fixture, result, tool_result, tool_use};

#[tokio::test]
async fn a_pause_waits_for_the_step_under_way_and_resume_continues_it() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .say(tool_use("a", "Bash", json!({"command": "cargo test"})))
        .await;
    fixture
        .until(&job, |job| job.step.as_deref() == Some("Bash cargo test"))
        .await;
    let (answer, is_error) = fixture.call("pause", json!({"job": job})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "pausing");
    assert!(
        tokio::time::timeout(Duration::from_millis(200), claude.signal())
            .await
            .is_err(),
        "the step under way finishes first"
    );
    claude.say(tool_result("a")).await;
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "paused", "{snapshot}");
    assert_eq!(snapshot["note"], "Paused after a step finished.");
    assert!(snapshot.get("report").is_none());

    let (answer, is_error) = fixture
        .call(
            "resume",
            json!({"job": job, "message": "Also update the docs"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "working");
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(again.option("--resume"), Some(SESSION));
    assert_eq!(again.cwd, claude.cwd);
    assert_eq!(again.read_input().await, "Also update the docs");
    let worktrees = fixture
        .linux
        .git()
        .iter()
        .filter(|args| args.first().map(String::as_str) == Some("worktree"))
        .count();
    assert_eq!(worktrees, 1, "the same worktree and branch");
    again.say(result("## What I did\nAll of it", false)).await;
    again.exit(0).await;
    assert_eq!(fixture.waited(&job).await["state"], "review");
}

#[tokio::test(start_paused = true)]
async fn a_pause_cuts_a_long_step_short_after_a_minute() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .say(tool_use("a", "Bash", json!({"command": "sleep 600"})))
        .await;
    claude
        .say(tool_use(
            "b",
            "mcp__host__job_start",
            json!({"command": "npm run dev"}),
        ))
        .await;
    fixture
        .until(&job, |job| {
            job.step.as_deref() == Some("mcp__host__job_start npm run dev")
        })
        .await;
    let started = tokio::time::Instant::now();
    fixture.team.pause(&job).await.unwrap();
    assert_eq!(claude.signal().await, Some(Signal::Int));
    assert!(started.elapsed() >= Duration::from_secs(60));
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Paused)
        .await;
    let note = fixture.team.job(&job).unwrap().note.unwrap();
    assert!(note.contains("may be incomplete"), "{note}");
    assert!(note.contains("npm run dev"), "{note}");
}

#[tokio::test]
async fn replies_continue_a_finished_task_in_the_same_conversation() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    claude.say(result("first report", false)).await;
    claude.exit(0).await;
    assert_eq!(fixture.waited(&job).await["state"], "review");
    let (answer, is_error) = fixture.call("resume", json!({"job": job})).await;
    assert!(is_error, "only paused tasks resume");
    assert!(answer["error"].as_str().unwrap().contains("paused"));
    let (answer, is_error) = fixture
        .call(
            "reply",
            json!({"job": job, "message": "Why did you change b.rs?"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "working");
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(again.option("--resume"), Some(SESSION));
    assert_eq!(again.read_input().await, "Why did you change b.rs?");
    again.say(result("Because", false)).await;
    again.exit(0).await;
    assert_eq!(fixture.waited(&job).await["report"], "Because");
}

#[tokio::test]
async fn cancel_ends_claude_code_for_good() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let (answer, is_error) = fixture.call("cancel", json!({"job": job})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(claude.signal().await, Some(Signal::Term));
    claude.exit(143).await;
    assert_eq!(fixture.waited(&job).await["state"], "cancelled");
    let (answer, _) = fixture
        .call("reply", json!({"job": job, "message": "more"}))
        .await;
    assert!(answer["error"].as_str().unwrap().contains("cancelled"));
    let (answer, _) = fixture.call("cancel", json!({"job": job})).await;
    assert!(answer["error"].as_str().unwrap().contains("finished"));
}

#[tokio::test]
async fn a_paused_task_is_cancelled_without_a_run() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    fixture.team.pause(&job).await.unwrap();
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Paused)
        .await;
    let cancelled = fixture
        .team
        .cancel(&job, cm_proto::TeamSpeaker::User)
        .await
        .unwrap();
    assert_eq!(cancelled.state, TeamJobState::Cancelled);
}

#[tokio::test]
async fn stopping_the_daemon_pauses_running_tasks() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let team = Arc::clone(&fixture.team);
    let stopping = tokio::spawn(async move { team.shutdown().await });
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    stopping.await.unwrap();
    let paused = fixture.team.job(&job).unwrap();
    assert_eq!(paused.state, TeamJobState::Paused);
    assert!(paused.note.unwrap().contains("Resume it"));
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert_eq!(stored[0].state, "paused");
    assert_eq!(stored[0].session_id.as_deref(), Some(SESSION));
    let (answer, _) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t"}),
        )
        .await;
    assert!(answer["error"].as_str().unwrap().contains("stopping"));
}

#[tokio::test]
async fn a_new_daemon_queues_again_what_the_last_one_left_running() {
    let fixture = fixture().await;
    let record = |id: &str, state: &str, session: Option<&str>| TeamJobRecord {
        id: id.into(),
        leader: fixture.main,
        helper: Some(fixture.helper),
        agent: None,
        helper_name: "Lucky".into(),
        title: "Task".into(),
        state: state.into(),
        branch: format!("cm/lucky/{id}"),
        worktree: fixture
            .repo
            .join(format!(".claude/worktrees/cm-lucky-{id}"))
            .display()
            .to_string(),
        base: "abc".into(),
        session_id: session.map(str::to_owned),
        model: None,
        effort: None,
        summary: None,
        note: None,
        changed_files: None,
        timeout_minutes: 60,
        worked_seconds: 0,
        outcome: None,
        pending_message: None,
        task: None,
        cleaned: false,
        run_started_at: None,
        run_ended_at: None,
        created_at: Timestamp::now(),
        updated_at: Timestamp::now(),
        parent_conversation: None,
        parent_desktop: false,
        number: 1,
        priority: "normal".into(),
        rank: 0,
        eligibility: "{}".into(),
        depends_on: "[]".into(),
        folder: String::new(),
        origin_cwd: None,
        base_ref: None,
        spec: None,
        criteria: None,
        round: 0,
        avoid_worker: None,
        team: None,
        role: None,
        goal: None,
        is_legacy: false,
        handovers: 0,
        avoid_cause: None,
        failed_members: None,
        asked_model: None,
        asked_effort: None,
    };
    let records = [
        record("t0001", "working", Some(SESSION)),
        record("t0002", "starting", None),
        record("t0003", "done", Some(SESSION)),
    ];
    fixture
        .store
        .call(move |store| {
            for record in &records {
                store.save_team_job(record)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let (linux, _claudes) = super::super::testing::FakeLinux::new();
    let team = Team::new(
        fixture.store.clone(),
        fixture.events.clone(),
        fixture.instances.clone(),
        linux,
        crate::team::testing::computer(&fixture.root),
        Box::new(|| cm_model::Language::En),
    );
    team.recover().await;
    let state = |id: &str| team.job(id).unwrap().state;
    // Both wait for their worker again and go on by themselves.
    assert_eq!(state("t0001"), TeamJobState::Queued);
    assert_eq!(state("t0002"), TeamJobState::Queued);
    assert_eq!(state("t0003"), TeamJobState::Done);
    assert_eq!(team.jobs().len(), 3);
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert!(
        stored
            .iter()
            .all(|job| job.state != "working" && job.state != "starting")
    );
}

#[tokio::test]
async fn runs_that_end_without_a_good_report_say_why() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .ending
        .take()
        .unwrap()
        .send(NoticeCode::InstanceStopping)
        .unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    claude.exit(255).await;
    // It goes on by itself once Lucky has room again (`recovery`), saying why it stopped.
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    assert!(
        fixture
            .team
            .job(&job)
            .unwrap()
            .note
            .unwrap()
            .contains("Lucky's sandbox stopped")
    );
    fixture
        .team
        .cancel(&job, cm_proto::TeamSpeaker::User)
        .await
        .unwrap();

    let (job, claude) = fixture.started(json!({})).await;
    claude
        .say(result("API error: 400 invalid_request_error", true))
        .await;
    claude.exit(1).await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "failed");
    assert!(
        snapshot["note"]
            .as_str()
            .unwrap()
            .contains("API error: 400 invalid_request_error")
    );
    assert_eq!(snapshot["report"], "API error: 400 invalid_request_error");

    let (job, claude) = fixture.started(json!({})).await;
    claude.exit(1).await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "failed");
    assert!(
        snapshot["note"]
            .as_str()
            .unwrap()
            .contains("without a report (exit code 1)")
    );
}

#[tokio::test]
async fn a_helper_that_cannot_start_fails_the_task() {
    let fixture = fixture().await;
    *fixture.linux.prepare_error.lock().unwrap() = Some("the account has no proxy".into());
    let (answer, _) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t"}),
        )
        .await;
    let job = answer["job"].as_str().unwrap();
    let snapshot = fixture.waited(job).await;
    assert_eq!(snapshot["state"], "failed");
    assert!(
        snapshot["note"]
            .as_str()
            .unwrap()
            .contains("Lucky's sandbox could not start: the account has no proxy")
    );
}
