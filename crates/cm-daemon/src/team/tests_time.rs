//! Tasks have no time limit: one the main account asks for is taken and ignored, and only
//! getting a run going has a bound of its own (`runner::SETUP_LIMIT`). How long a helper may
//! stay quiet is in `supervise_tests.rs`.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{Signal, TeamJobState};
use serde_json::json;

use super::{fixture, result, tool_result, tool_use};

#[tokio::test(start_paused = true)]
async fn a_time_limit_from_the_main_account_is_taken_and_ignored() {
    let mut fixture = fixture().await;
    for odd in [json!(0), json!(-5), json!("90"), json!(1.5)] {
        let (answer, is_error) = fixture
            .call(
                "delegate",
                json!({"account": "Lucky", "task": "x", "title": "t", "timeout_minutes": odd}),
            )
            .await;
        assert!(!is_error, "{odd}: {answer}");
        let id = answer["job"].as_str().unwrap().to_owned();
        let mut claude = fixture.claudes.recv().await.unwrap();
        fixture
            .team
            .cancel(&id, cm_proto::TeamSpeaker::User)
            .await
            .unwrap();
        assert_eq!(claude.signal().await, Some(Signal::Term));
        claude.exit(143).await;
        fixture
            .until(&id, |job| job.state == TeamJobState::Cancelled)
            .await;
    }
    let (job, mut claude) = fixture.started(json!({"timeout_minutes": 1})).await;
    claude
        .say(tool_use("a", "Bash", json!({"command": "cargo test"})))
        .await;
    assert!(
        tokio::time::timeout(Duration::from_secs(10 * 60), claude.signal())
            .await
            .is_err(),
        "a step goes on past the minute it was given"
    );
    claude.say(tool_result("a")).await;
    claude.say(result("## Done", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert!(
        stored.iter().all(|job| job.timeout_minutes == 240),
        "the unused column holds the constant"
    );
}

#[tokio::test(start_paused = true)]
async fn a_helper_whose_linux_never_gets_ready_fails_after_half_an_hour() {
    let fixture = fixture().await;
    *fixture.linux.booting.lock().unwrap() = Some(Arc::new(tokio::sync::Semaphore::new(0)));
    let started = tokio::time::Instant::now();
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    while fixture.team.job(&job).unwrap().state != TeamJobState::Failed {
        assert!(
            started.elapsed() < Duration::from_secs(31 * 60),
            "it waited on"
        );
        tokio::time::sleep(Duration::from_secs(30)).await;
    }
    assert!(started.elapsed() >= Duration::from_secs(30 * 60));
    let failed = fixture.team.job(&job).unwrap();
    assert_eq!(
        failed.note_kind,
        Some(cm_proto::TeamNoteKind::HelperDidNotStart)
    );
    let note = failed.note.unwrap();
    assert!(
        note.contains("getting the run going took longer than 30 minutes"),
        "{note}"
    );
}
