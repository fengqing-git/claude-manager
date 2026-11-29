//! What the main account does with what comes back, through the tools and the scripted helper
//! Linux: it tries a stopped task again (`retry`, twice in a row at most), accepts several
//! tasks in one call, hears what the user told a helper apart from what helpers write, and a
//! task that failed for its helper's sign-in goes on by itself once someone signs in again.
#![cfg(unix)]

use std::time::Duration;

use cm_proto::{
    Event, SteerTeamJob, TeamHistoryEntry, TeamJobState, TeamNotificationKind, TeamRestReason,
    TeamSpeaker, TeamSteerWhen,
};
use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::team::orders::retry::{MAX_LEADER_RETRIES, RETRYING};
use crate::team::recovery::MAX_RETRIES;
use crate::team::scheduler::plan::WorkerKey;
use crate::team::testing::FakeClaude;
use crate::team::tests::{Fixture, SESSION, fixture, result};

const SIGNED_OUT: &str = "Failed to authenticate: OAuth session expired and could not be refreshed";

/// The next `claude` run, without hanging the suite when none starts.
async fn next(claudes: &mut UnboundedReceiver<FakeClaude>) -> FakeClaude {
    tokio::time::timeout(Duration::from_secs(20), claudes.recv())
        .await
        .expect("a run starts")
        .expect("the fake Linux is there")
}

/// Whether a run starts within a moment.
async fn starts(claudes: &mut UnboundedReceiver<FakeClaude>) -> bool {
    tokio::time::timeout(Duration::from_millis(300), claudes.recv())
        .await
        .is_ok()
}

/// Ends the run the way a sign-in Anthropic would not renew does.
async fn fail_signed_out(fixture: &Fixture, job: &str, claude: &FakeClaude) {
    claude.say(result(SIGNED_OUT, true)).await;
    claude.exit(1).await;
    fixture
        .until(job, |job| job.state == TeamJobState::Failed)
        .await;
}

fn retries_by(history: &cm_proto::TeamJobHistory) -> Vec<Option<TeamSpeaker>> {
    history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Retry(retry) => Some(retry.by),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_main_account_tries_a_stopped_task_again_twice_in_a_row_at_most() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    let (job, claude) = fixture.started(json!({})).await;
    let (running, is_error) = fixture.call("retry", json!({"job": job})).await;
    assert!(is_error, "{running}");
    assert!(
        running["error"].as_str().unwrap().contains("still running"),
        "{running}"
    );
    fail_signed_out(&fixture, &job, &claude).await;
    for _ in 0..MAX_LEADER_RETRIES {
        let (retried, is_error) = fixture.call("retry", json!({"job": job})).await;
        assert!(!is_error, "{retried}");
        assert_eq!(retried["state"], "queued", "{retried}");
        assert!(
            retried["next"]
                .as_str()
                .unwrap()
                .contains("uses no review round"),
            "{retried}"
        );
        let waiting = fixture.team.job(&job).unwrap().waiting.unwrap();
        assert_eq!(
            waiting.rest,
            Some(TeamRestReason::StartFailures),
            "it waits out its helper's rest after the quick failure"
        );
        assert!(!starts(&mut fixture.claudes).await);
        fixture
            .team
            .rests
            .lock()
            .unwrap()
            .worked(&WorkerKey::Account(fixture.helper));
        fixture.team.schedule().await;
        let mut again = next(&mut fixture.claudes).await;
        assert_eq!(
            again.option("--resume"),
            Some(SESSION),
            "the same conversation"
        );
        let input = again.read_input().await;
        assert!(input.starts_with(RETRYING), "{input}");
        assert!(
            input.contains("Continue from where you left off"),
            "{input}"
        );
        assert_eq!(fixture.team.job(&job).unwrap().round, 0, "no review round");
        fail_signed_out(&fixture, &job, &again).await;
    }
    let (refused, is_error) = fixture.call("retry", json!({"job": job})).await;
    assert!(is_error, "{refused}");
    assert!(
        refused["error"].as_str().unwrap().contains("tell the user"),
        "{refused}"
    );
    let history = fixture.team.history(&job).await.unwrap();
    assert_eq!(retries_by(&history), [Some(TeamSpeaker::Leader); 2]);

    // The person's 再試一次 starts the count afresh.
    fixture.team.retry(&job).await.unwrap();
    let again = next(&mut fixture.claudes).await;
    fail_signed_out(&fixture, &job, &again).await;
    let (retried, is_error) = fixture.call("retry", json!({"job": job})).await;
    assert!(!is_error, "{retried}");
}

#[tokio::test]
async fn accept_takes_several_tasks_and_one_it_cannot_accept_holds_back_none() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    let mut ids = Vec::new();
    for _ in 0..2 {
        let (job, claude) = fixture.started(json!({})).await;
        claude.say(result("## Done\nFixed it.", false)).await;
        claude.exit(0).await;
        fixture
            .until(&job, |job| job.state == TeamJobState::Review)
            .await;
        ids.push(job);
    }
    let (both, is_error) = fixture
        .call("accept", json!({"job": ids[0], "jobs": [ids[1]]}))
        .await;
    assert!(is_error, "{both}");
    assert!(both["error"].as_str().unwrap().contains("not both"));
    let (none, is_error) = fixture.call("accept", json!({"jobs": []})).await;
    assert!(is_error, "{none}");
    let many: Vec<String> = (0..65).map(|n| format!("T-{n:04}")).collect();
    let (too_many, is_error) = fixture.call("accept", json!({"jobs": many})).await;
    assert!(is_error, "{too_many}");

    let (answer, is_error) = fixture
        .call(
            "accept",
            json!({"jobs": [ids[0], "T-0099", ids[1], ids[0]], "note": "Merged both; tests pass."}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let results = answer["results"].as_array().unwrap();
    assert_eq!(results.len(), 3, "each task once: {answer}");
    assert_eq!(results[0]["accepted"], true);
    assert_eq!(results[0]["job"], ids[0].as_str());
    assert_eq!(results[0]["state"], "done");
    assert_eq!(results[1]["accepted"], false);
    assert_eq!(results[1]["job"], "T-0099");
    assert!(
        results[1]["error"]
            .as_str()
            .unwrap()
            .contains("there is no task"),
        "{answer}"
    );
    assert_eq!(results[2]["accepted"], true);
    assert_eq!(results[2]["state"], "done");
    assert_eq!(
        (answer["accepted"].as_u64(), answer["refused"].as_u64()),
        (Some(2), Some(1))
    );
    for id in &ids {
        assert_eq!(fixture.team.job(id).unwrap().state, TeamJobState::Done);
    }
    let (again, is_error) = fixture.call("accept", json!({"jobs": [ids[1]]})).await;
    assert!(!is_error, "{again}");
    assert_eq!(again["results"][0]["accepted"], false);
    assert!(
        again["results"][0]["error"]
            .as_str()
            .unwrap()
            .contains("accepted already")
    );
}

#[tokio::test]
async fn what_the_user_tells_a_helper_reaches_the_main_account_apart_from_helpers_words() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    fixture
        .team
        .steer(SteerTeamJob {
            job: job.clone(),
            message: "Use port 9000, not 8080.".into(),
            images: Vec::new(),
            when: TeamSteerWhen::Now,
        })
        .await
        .unwrap();
    let notes = fixture.team.notifications().await;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert_eq!(notes[0].kind, TeamNotificationKind::UserMessage);
    assert_eq!(notes[0].text, "Use port 9000, not 8080.");
    assert_eq!(notes[0].helper, "Lucky");
    assert_eq!(notes[0].state, Some(TeamJobState::Working));
    assert_eq!(
        notes[0].branch.as_deref(),
        Some(format!("cm/lucky/{job}").as_str())
    );

    // The main account's own words to the helper are no news to it.
    let (sent, is_error) = fixture
        .call(
            "message_task",
            json!({"job": job, "text": "Also update the docs."}),
        )
        .await;
    assert!(!is_error, "{sent}");
    assert_eq!(fixture.team.notifications().await.len(), 1);

    let (waited, is_error) = fixture
        .call("wait", json!({"jobs": [job], "wait_ms": 20000}))
        .await;
    assert!(!is_error, "{waited}");
    assert_eq!(
        waited["userMessages"][0]["text"],
        "Use port 9000, not 8080."
    );
    assert_eq!(waited["userMessages"][0]["helper"], "Lucky");
    assert!(waited.get("helperMessages").is_none(), "{waited}");
    assert!(fixture.team.notifications().await.is_empty(), "handed over");
}

#[tokio::test]
async fn a_long_message_from_the_user_is_cut_and_its_images_are_counted() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    fixture
        .team
        .tell_user_message(&job, &"x".repeat(5_000), 2)
        .await;
    let notes = fixture.team.notifications().await;
    let text = &notes[0].text;
    assert!(text.chars().count() < 2_100, "{}", text.chars().count());
    assert!(text.contains("characters left out"), "{text}");
    assert!(text.ends_with("(2 images attached)"), "{text}");
}

#[tokio::test]
async fn a_task_that_failed_for_its_sign_in_goes_on_once_someone_signs_in_again() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    fixture.team.follow_sign_ins();
    let lucky = fixture.helper;
    let status = move |is_ended: bool| {
        let mut status = cm_proto::InstanceStatus::stopped(jiff::Timestamp::now());
        status.signed_in_as = Some("seat@example.com".into());
        status.sign_in_ended = is_ended;
        Event::InstanceStatus(Box::new(cm_proto::StatusChanged {
            instance: lucky,
            status,
        }))
    };
    // The account's first word is not a sign-in coming back.
    fixture.events.publish(status(false));
    let (job, claude) = fixture.started(json!({})).await;
    fail_signed_out(&fixture, &job, &claude).await;

    // Failed too long ago: it waits for the person.
    let ended_at = fixture.team.job(&job).unwrap().run_ended_at;
    fixture.team.board().get_mut(&job).unwrap().job.run_ended_at =
        Some(jiff::Timestamp::now() - jiff::SignedDuration::from_hours(80));
    fixture.events.publish(status(true));
    fixture.events.publish(status(false));
    assert!(!starts(&mut fixture.claudes).await);
    fixture.team.board().get_mut(&job).unwrap().job.run_ended_at = ended_at;

    for _ in 0..MAX_RETRIES {
        fixture.events.publish(status(true));
        assert!(!starts(&mut fixture.claudes).await, "not while it is ended");
        fixture.events.publish(status(false));
        let mut again = next(&mut fixture.claudes).await;
        assert_eq!(again.option("--resume"), Some(SESSION));
        let input = again.read_input().await;
        assert!(input.starts_with(RETRYING), "{input}");
        assert!(input.contains("not signed in"), "{input}");
        fail_signed_out(&fixture, &job, &again).await;
    }
    // A sign-in that keeps ending cannot keep it running.
    fixture.events.publish(status(true));
    fixture.events.publish(status(false));
    assert!(!starts(&mut fixture.claudes).await);
    let history = fixture.team.history(&job).await.unwrap();
    assert_eq!(retries_by(&history), [None; 3], "tried again by itself");
}
