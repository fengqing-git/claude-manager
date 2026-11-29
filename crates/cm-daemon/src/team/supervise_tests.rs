//! Runs whose helper stops answering end rather than stay working: a program that reported
//! and does not end, an error after the report, an account that stopped or started again
//! under the run, and a helper that went quiet for longer than it may (`watchdog`), whose
//! task then goes on with a check-in. No run ends for how long it took.
#![cfg(unix)]

use std::time::Duration;

use cm_proto::{Signal, TeamJobState, TeamNotificationKind};
use serde_json::json;
use tokio::time::Instant;

use crate::runtime::SessionInput;
use crate::team::testing::FakeClaude;
use crate::team::tests::{Fixture, SESSION, fixture, result, tool_result, tool_use};
use crate::team::watchdog::{WATCHDOG, Watchdog, check_in};

const MINUTE: Duration = Duration::from_secs(60);

/// The next signal the run sends its program, failing the test when none comes.
async fn signalled(claude: &mut FakeClaude) -> Option<Signal> {
    tokio::time::timeout(Duration::from_secs(10), claude.signal())
        .await
        .expect("the run signals its program")
}

/// The run ended so that the task goes on in its conversation: paused, or queued again by
/// the policy for runs whose worker vanished.
fn goes_on(job: &cm_proto::TeamJob) -> bool {
    matches!(job.state, TeamJobState::Paused | TeamJobState::Queued) && job.session.is_some()
}

/// Watchdogs short enough for a test, on this test's thread.
fn short(fixture: &Fixture) -> &Fixture {
    WATCHDOG.with(|watchdog| {
        watchdog.set(Some(Watchdog {
            report_exit: Duration::from_millis(300),
            account_gone: Duration::from_millis(300),
            liveness_every: Duration::from_millis(100),
            quiet_between: Duration::from_secs(2),
            quiet_during: Duration::from_secs(2),
            quiet_most: Duration::from_secs(2),
        }));
    });
    fixture
}

/// Waits, on the paused clock, for the run's TERM: none within `before`, one by `by` more.
async fn stopped_after(claude: &mut FakeClaude, before: Duration, by: Duration) -> Duration {
    let quiet_from = Instant::now();
    assert!(
        tokio::time::timeout(before, claude.signal()).await.is_err(),
        "no signal within {before:?}"
    );
    let signal = tokio::time::timeout(by, claude.signal()).await;
    assert_eq!(signal.expect("stopped in time"), Some(Signal::Term));
    quiet_from.elapsed()
}

/// Ends the stopped run, lets the task go on, and returns the next run with what it read.
async fn next_run(fixture: &mut Fixture, job: &str, claude: FakeClaude) -> (FakeClaude, String) {
    claude.exit(143).await;
    fixture
        .until(job, |job| job.state == TeamJobState::Queued)
        .await;
    fixture.team.schedule().await;
    let mut next = tokio::time::timeout(Duration::from_secs(20), fixture.claudes.recv())
        .await
        .expect("the task goes on")
        .unwrap();
    assert_eq!(
        next.option("--resume"),
        Some(SESSION),
        "in its conversation"
    );
    let input = next.read_input().await;
    (next, input)
}

#[tokio::test]
async fn a_helper_that_reported_and_never_ends_is_ended_with_its_report() {
    let mut fixture = fixture().await;
    short(&fixture);
    let (job, mut claude) = fixture.started(json!({})).await;
    claude.say(result("## Done\nFixed the reader", false)).await;
    // Its input closes after the report; the program then keeps running.
    assert!(
        tokio::time::timeout(Duration::from_secs(10), claude.input_ends())
            .await
            .unwrap()
    );
    assert_eq!(signalled(&mut claude).await, Some(Signal::Term));
    claude.exit(143).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let ended = fixture.team.job(&job).unwrap();
    assert!(
        ended
            .summary
            .as_deref()
            .is_some_and(|summary| summary.contains("Fixed the reader")),
        "{ended:?}"
    );
}

#[tokio::test]
async fn an_error_after_the_report_does_not_undo_the_work() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    claude.say(result("## Done\nFixed the reader", false)).await;
    claude
        .say(result(
            "API Error: Connection error (stream disconnected before completion)",
            true,
        ))
        .await;
    claude.exit(1).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let ended = fixture.team.job(&job).unwrap();
    assert!(
        ended
            .summary
            .as_deref()
            .is_some_and(|summary| summary.contains("Fixed the reader")),
        "{ended:?}"
    );
    let kept = fixture.team.report(&job).await.unwrap();
    assert!(kept.contains("Fixed the reader"), "{kept}");
}

#[tokio::test]
async fn a_run_whose_account_stopped_ends_though_its_output_never_does() {
    let mut fixture = fixture().await;
    short(&fixture);
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .ending
        .take()
        .unwrap()
        .send(cm_proto::NoticeCode::InstanceStopping)
        .unwrap();
    // No exit ever comes: the session was lost with the Linux.
    fixture.until(&job, goes_on).await;
    drop(claude);
}

#[tokio::test]
async fn a_run_ends_when_its_helper_s_linux_started_again_under_it() {
    let mut fixture = fixture().await;
    short(&fixture);
    let (job, claude) = fixture.started(json!({})).await;
    *fixture.linux.started.lock().unwrap() = Some(jiff::Timestamp::now());
    fixture.until(&job, goes_on).await;
    drop(claude);
}

#[tokio::test(start_paused = true)]
async fn a_helper_quiet_between_steps_for_20_minutes_is_stopped_and_asked_to_check() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let quiet = stopped_after(&mut claude, 20 * MINUTE - Duration::from_secs(5), MINUTE).await;
    assert!(quiet < 20 * MINUTE + Duration::from_secs(5), "{quiet:?}");
    claude.exit(143).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let waiting = fixture.team.job(&job).unwrap();
    assert_eq!(
        waiting.note_kind,
        Some(cm_proto::TeamNoteKind::Unresponsive)
    );
    let kinds: Vec<_> = fixture
        .team
        .notifications()
        .await
        .iter()
        .map(|notification| notification.kind)
        .collect();
    assert_eq!(
        kinds,
        [TeamNotificationKind::Paused],
        "its conversation hears why"
    );
    fixture.team.schedule().await;
    let mut next = tokio::time::timeout(Duration::from_secs(20), fixture.claudes.recv())
        .await
        .expect("the task goes on")
        .unwrap();
    assert_eq!(
        next.option("--resume"),
        Some(SESSION),
        "in its conversation"
    );
    assert_eq!(next.read_input().await, check_in(20, None));
    let history = fixture.team.history(&job).await.unwrap();
    let said = history
        .entries
        .iter()
        .find_map(|entry| match entry {
            cm_proto::TeamHistoryEntry::Attempt(attempt) => attempt.note.clone(),
            _ => None,
        })
        .expect("the stopped run is in the history");
    assert_eq!(
        said,
        "Lucky showed no output for 20 minutes between steps, so Claude Manager stopped the \
         run and asked Lucky to check where things stand and continue."
    );
    next.say(result("## Done\nChecked and finished", false))
        .await;
    next.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(fixture.team.board().get(&job).unwrap().check_ins, 0);
}

#[tokio::test(start_paused = true)]
async fn a_step_may_be_quiet_for_3_hours_and_its_check_in_names_it() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .say(tool_use(
            "toolu_1",
            "Bash",
            json!({"command": "cargo build --release"}),
        ))
        .await;
    fixture
        .until(&job, |job| {
            job.step.as_deref() == Some("Bash cargo build --release")
        })
        .await;
    // A command waiting 45 or 72 minutes on another machine's build queue goes on.
    let quiet = stopped_after(&mut claude, 180 * MINUTE - Duration::from_secs(10), MINUTE).await;
    assert!(quiet < 180 * MINUTE + Duration::from_secs(5), "{quiet:?}");
    let (_next, input) = next_run(&mut fixture, &job, claude).await;
    assert_eq!(input, check_in(180, Some("Bash cargo build --release")));
    assert!(
        input.contains(
            "no output for 180 minutes while the step \"Bash cargo build --release\" ran"
        ),
        "{input}"
    );
}

#[tokio::test(start_paused = true)]
async fn after_a_30_minute_quiet_the_run_may_be_quiet_for_an_hour() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    claude
        .say(tool_use(
            "toolu_1",
            "Bash",
            json!({"command": "cargo test"}),
        ))
        .await;
    tokio::time::sleep(30 * MINUTE).await;
    claude.say(tool_result("toolu_1")).await;
    // Between steps now, where 20 minutes would do: twice the 30 it came through.
    let quiet = stopped_after(&mut claude, 59 * MINUTE, 2 * MINUTE).await;
    assert!(quiet < 60 * MINUTE + Duration::from_secs(5), "{quiet:?}");
    // Claude Code ignores it, so it is killed.
    assert_eq!(signalled(&mut claude).await, Some(Signal::Kill));
    assert!(claude.terminate.is_cancelled());
    claude.exit(137).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let note = fixture.team.job(&job).unwrap().note.unwrap();
    assert!(
        note.starts_with("Lucky showed no output for 60 minutes between steps"),
        "{note}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_run_that_keeps_showing_progress_goes_on_for_hours() {
    let mut fixture = fixture().await;
    let started = Instant::now();
    let (job, mut claude) = fixture.started(json!({"timeout_minutes": 60})).await;
    for step in 0..32 {
        let id = format!("toolu_{step}");
        claude
            .say(tool_use(&id, "Bash", json!({"command": "cargo test"})))
            .await;
        tokio::time::sleep(7 * MINUTE).await;
        claude.say(tool_result(&id)).await;
        tokio::time::sleep(7 * MINUTE).await;
    }
    assert!(started.elapsed() > 7 * 60 * MINUTE, "past any old limit");
    while let Ok(input) = claude.input.try_recv() {
        assert!(!matches!(input, SessionInput::Signal(_)), "{input:?}");
    }
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Working);
    claude.say(result("## Done\nAll green", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test(start_paused = true)]
async fn a_helper_that_stays_quiet_after_three_check_ins_fails_and_says_so() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    for check in 1..=3 {
        assert_eq!(signalled_quiet(&mut claude).await, Some(Signal::Term));
        let (next, input) = next_run(&mut fixture, &job, claude).await;
        assert_eq!(input, check_in(20, None), "check-in {check}");
        claude = next;
    }
    assert_eq!(signalled_quiet(&mut claude).await, Some(Signal::Term));
    claude.exit(143).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Failed)
        .await;
    let failed = fixture.team.job(&job).unwrap();
    assert_eq!(failed.note_kind, Some(cm_proto::TeamNoteKind::GaveUp));
    assert_eq!(
        failed.note.as_deref(),
        Some(
            "Lucky showed no progress again after Claude Manager asked it 3 times to check \
             where things stand and continue: the last run gave no output for 20 minutes and \
             was stopped. Check Lucky, then try the task again or reassign it."
        )
    );
    let last = fixture
        .team
        .notifications()
        .await
        .last()
        .map(|told| told.kind);
    assert_eq!(last, Some(TeamNotificationKind::Failed), "told at once");
}

/// The TERM a run gets once its helper has been quiet between steps for long enough.
async fn signalled_quiet(claude: &mut FakeClaude) -> Option<Signal> {
    tokio::time::timeout(21 * MINUTE, claude.signal())
        .await
        .expect("stopped after 20 minutes")
}
