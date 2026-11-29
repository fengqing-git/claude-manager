//! Tasks that get done without a person stepping in for what passes by itself: a run that
//! fails as it starts for a passing reason is tried again (three more times at most, its
//! worker resting in between, in its own worktree), a worker that goes away while working
//! has its task go on, a worker out of quota rests until its reset while the task waits, and
//! the conversation hears once the tries are used up.

use cm_proto::{
    TeamAttemptCause, TeamHistoryEntry, TeamJobState, TeamNewTask, TeamNotificationKind,
    TeamPriority, TeamRestReason, TeamSpeaker, TeamWaitReason,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::limits::set_task_limit;
use super::{Fixture, SESSION, fixture, result};
use crate::team::jobs::CONTINUE;
use crate::team::note::Note;
use crate::team::scheduler::plan::WorkerKey;
use crate::team::testing::FakeClaude;

const ORGANIZATION: &str = "Unable to verify organization for the current authentication token";

impl Fixture {
    async fn one_task(&self) -> String {
        let folder = self.repo.join("src");
        let task = TeamNewTask {
            title: "Fix login".into(),
            task: "Fix the login test".into(),
            criteria: None,
            priority: Some(TeamPriority::Normal),
            eligibility: None,
            depends_on: Vec::new(),
            base: None,
            model: None,
            effort: None,
            timeout_minutes: None,
            work: None,
            risk: None,
            role: None,
        };
        self.team
            .create_tasks(
                self.main,
                folder.to_str().unwrap(),
                vec![task],
                TeamSpeaker::Leader,
            )
            .await
            .unwrap()
            .remove(0)
            .id
    }

    /// Lets Lucky work again now, as its rest would after a while, and runs a pass.
    async fn rested(&self) {
        self.team
            .rests
            .lock()
            .unwrap()
            .worked(&WorkerKey::Account(self.helper));
        self.team.schedule().await;
    }

    /// The next run, or a failure rather than a hang when none starts.
    async fn next_claude(&mut self) -> FakeClaude {
        tokio::time::timeout(std::time::Duration::from_secs(20), self.claudes.recv())
            .await
            .expect("a run starts")
            .unwrap()
    }

    fn kinds(notifications: &[cm_proto::TeamNotification]) -> Vec<TeamNotificationKind> {
        notifications
            .iter()
            .map(|notification| notification.kind)
            .collect()
    }

    async fn note(&self, id: &str) -> Option<Note> {
        self.team
            .board()
            .get(id)
            .and_then(|entry| entry.note.clone())
    }
}

/// Fails the run the way an organization's sign-in check does, before any conversation.
async fn fail_at_start(claude: &mut FakeClaude) {
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude.say(result(ORGANIZATION, true)).await;
    claude.exit(1).await;
}

#[tokio::test]
async fn a_start_that_fails_for_a_passing_reason_is_tried_three_more_times_then_told() {
    let mut fixture = fixture().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let branch = fixture.team.job(&id).unwrap().branch;
    for attempt in 2..=4 {
        let mut claude = fixture.next_claude().await;
        fail_at_start(&mut claude).await;
        fixture
            .until(&id, |job| job.state == TeamJobState::Queued)
            .await;
        assert!(
            matches!(fixture.note(&id).await, Some(Note::Retrying { attempt: a, of: 4, ref reason }) if a == attempt && reason.contains(ORGANIZATION)),
            "{:?}",
            fixture.note(&id).await
        );
        assert!(
            fixture.team.notifications().await.is_empty(),
            "a try that will be made again is no news"
        );
        // The worker rests before the next try.
        fixture.team.schedule().await;
        let waiting = fixture.team.job(&id).unwrap().waiting.unwrap();
        assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
        assert_eq!(waiting.rest, Some(TeamRestReason::StartFailures));
        fixture.rested().await;
    }
    let mut claude = fixture.next_claude().await;
    fail_at_start(&mut claude).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Failed)
        .await;
    assert!(
        matches!(
            fixture.note(&id).await,
            Some(Note::GaveUp { attempts: 4, .. })
        ),
        "{:?}",
        fixture.note(&id).await
    );
    assert_eq!(
        Fixture::kinds(&fixture.team.notifications().await),
        [TeamNotificationKind::Failed],
        "told at once"
    );
    let job = fixture.team.job(&id).unwrap();
    assert_eq!(
        job.branch, branch,
        "every try worked in the task's own worktree"
    );
    let history = fixture.team.history(&id).await.unwrap();
    let attempts: Vec<(TeamAttemptCause, TeamJobState)> = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Attempt(attempt) => Some((attempt.cause, attempt.outcome)),
            _ => None,
        })
        .collect();
    assert_eq!(
        attempts,
        [
            (TeamAttemptCause::Task, TeamJobState::Failed),
            (TeamAttemptCause::Retry, TeamJobState::Failed),
            (TeamAttemptCause::Retry, TeamJobState::Failed),
            (TeamAttemptCause::Retry, TeamJobState::Failed),
        ],
        "each try is in the timeline"
    );
}

#[tokio::test]
async fn a_failed_try_shows_back_in_the_queue_only_once_its_rest_and_history_are_kept() {
    let mut fixture = fixture().await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude().await;
    let mut events = fixture.events.subscribe();
    fail_at_start(&mut claude).await;
    // Looked at the moment it is told, as a scheduling pass or the app would.
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        loop {
            match events.recv().await {
                Ok(cm_proto::Event::TeamJob(job))
                    if job.id == id && job.state == TeamJobState::Queued =>
                {
                    break;
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(error) => panic!("{error}"),
            }
        }
    })
    .await
    .expect("the task is queued again");
    assert!(
        fixture
            .team
            .rests
            .lock()
            .unwrap()
            .resting(Timestamp::now())
            .contains_key(&WorkerKey::Account(fixture.helper)),
        "its worker rests already, so no pass starts the next try at once"
    );
    let entries = fixture.team.history(&id).await.unwrap().entries;
    assert!(
        matches!(
            entries.as_slice(),
            [.., TeamHistoryEntry::Attempt(attempt), TeamHistoryEntry::Retry(retry)]
                if attempt.outcome == TeamJobState::Failed && retry.by.is_none()
        ),
        "{entries:?}"
    );
}

#[tokio::test]
async fn a_try_that_works_ends_the_tries() {
    let mut fixture = fixture().await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude().await;
    fail_at_start(&mut claude).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    fixture.rested().await;
    let mut claude = fixture.next_claude().await;
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION}))
        .await;
    claude.say(result("## Done\nFixed", false)).await;
    claude.exit(0).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(fixture.team.board().get(&id).unwrap().retries, 0);
}

#[tokio::test]
async fn a_failure_that_does_not_pass_is_not_tried_again() {
    let mut fixture = fixture().await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude().await;
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(result("There's an issue with the selected model", true))
        .await;
    claude.exit(1).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Failed)
        .await;
    assert_eq!(
        Fixture::kinds(&fixture.team.notifications().await),
        [TeamNotificationKind::Failed]
    );
}

#[tokio::test]
async fn a_worker_that_dies_while_working_has_its_task_go_on_in_the_same_conversation() {
    let mut fixture = fixture().await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude().await;
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION}))
        .await;
    fixture.until(&id, |job| job.session.is_some()).await;
    // It had been working for a while.
    fixture
        .team
        .change(&id, false, |entry| {
            entry.job.run_started_at = Some(Timestamp::now() - SignedDuration::from_mins(10));
        })
        .await;
    claude.exit(137).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    assert!(
        matches!(fixture.note(&id).await, Some(Note::Interrupted { .. })),
        "{:?}",
        fixture.note(&id).await
    );
    assert_eq!(
        Fixture::kinds(&fixture.team.notifications().await),
        [TeamNotificationKind::Paused],
        "its conversation hears why it waits"
    );
    fixture.team.schedule().await;
    let mut next = fixture.next_claude().await;
    assert_eq!(next.option("--resume"), Some(SESSION));
    assert_eq!(next.read_input().await, CONTINUE);
    next.say(result("## Done\nFixed", false)).await;
    next.exit(0).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(
        Fixture::kinds(&fixture.team.notifications().await),
        [TeamNotificationKind::Finished],
        "the news it went on replaces the pause"
    );
}

#[tokio::test]
async fn a_worker_out_of_quota_rests_until_its_reset_and_the_task_waits() {
    let mut fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude().await;
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION}))
        .await;
    let reset = Timestamp::now()
        .checked_add(SignedDuration::from_hours(2))
        .unwrap();
    // The message's time is read to the minute.
    let reset = Timestamp::from_second(reset.as_second() / 60 * 60).unwrap();
    claude
        .say(result(
            &format!("Claude AI usage limit reached|{}", reset.as_second()),
            false,
        ))
        .await;
    claude.exit(0).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    assert_eq!(
        fixture.note(&id).await,
        Some(Note::LimitWait {
            worker: "Lucky".into(),
            until: reset,
            window: Some(cm_proto::TeamQuotaWindow::FiveHour),
        })
    );
    fixture.team.schedule().await;
    let waiting = fixture.team.job(&id).unwrap().waiting.unwrap();
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(TeamRestReason::Quota));
    assert_eq!(waiting.until, Some(reset));
    assert_eq!(
        Fixture::kinds(&fixture.team.notifications().await),
        [TeamNotificationKind::Paused]
    );
    assert_eq!(
        fixture.team.board().get(&id).unwrap().retries,
        0,
        "a limit is not a failed try"
    );
    let mut told = None;
    while let Ok(event) = events.try_recv() {
        if let cm_proto::Event::TeamRests(rests) = event {
            told = Some(rests);
        }
    }
    let rests = told.expect("the windows hear who rests");
    assert_eq!(rests.len(), 1);
    assert_eq!(rests[0].name, "Lucky");
    assert_eq!(rests[0].reason, TeamRestReason::Quota);
    assert_eq!(rests[0].until, Some(reset));
}

#[tokio::test]
async fn a_task_the_person_paused_is_not_tried_again_by_itself() {
    let mut fixture = fixture().await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let id = answer["job"].as_str().unwrap().to_owned();
    let mut claude = fixture.next_claude().await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Working)
        .await;
    fixture.team.pause(&id).await.unwrap();
    // Paused while it signs in, then the sign-in fails for a reason that passes.
    fail_at_start(&mut claude).await;
    fixture
        .until(&id, |job| {
            !matches!(job.state, TeamJobState::Pausing | TeamJobState::Working)
        })
        .await;
    let job = fixture.team.job(&id).unwrap();
    assert!(
        matches!(job.state, TeamJobState::Failed | TeamJobState::Paused),
        "{:?}",
        job.state
    );
    assert!(
        !matches!(fixture.note(&id).await, Some(Note::Retrying { .. })),
        "{:?}",
        fixture.note(&id).await
    );
    assert_eq!(fixture.team.board().get(&id).unwrap().retries, 0);
    fixture.rested().await;
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(400),
            fixture.claudes.recv()
        )
        .await
        .is_err(),
        "nothing starts it again"
    );
}

#[tokio::test]
async fn trying_again_by_hand_starts_the_automatic_tries_afresh() {
    let mut fixture = fixture().await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    for _ in 0..4 {
        let mut claude = fixture.next_claude().await;
        fail_at_start(&mut claude).await;
        fixture
            .until(&id, |job| {
                matches!(job.state, TeamJobState::Queued | TeamJobState::Failed)
            })
            .await;
        fixture.rested().await;
    }
    fixture
        .until(&id, |job| job.state == TeamJobState::Failed)
        .await;
    assert!(matches!(
        fixture.note(&id).await,
        Some(Note::GaveUp { attempts: 4, .. })
    ));

    fixture.team.retry(&id).await.unwrap();
    assert_eq!(fixture.team.board().get(&id).unwrap().retries, 0);
    let mut claude = fixture.next_claude().await;
    let task = claude.read_input().await;
    assert!(
        task.contains("[Trying again after the last run stopped]"),
        "{task}"
    );
    // The person's try fails the same way: Claude Manager tries again by itself.
    claude.say(result(ORGANIZATION, true)).await;
    claude.exit(1).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    assert!(
        matches!(
            fixture.note(&id).await,
            Some(Note::Retrying {
                attempt: 2,
                of: 4,
                ..
            })
        ),
        "{:?}",
        fixture.note(&id).await
    );
    let history = fixture.team.history(&id).await.unwrap();
    let last = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Attempt(attempt) => Some(attempt),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(last.len(), 5);
    assert!(
        last[1..4]
            .iter()
            .all(|attempt| attempt.cause == TeamAttemptCause::Retry && attempt.by.is_none()),
        "tried again by itself"
    );
    let asked: Vec<Option<TeamSpeaker>> = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Retry(retry) => Some(retry.by),
            _ => None,
        })
        .collect();
    assert_eq!(
        asked,
        [None, None, None, Some(TeamSpeaker::User), None],
        "each retry asked for shows, with who asked"
    );
    assert_eq!(
        (last[4].cause, last[4].by),
        (TeamAttemptCause::Retry, Some(TeamSpeaker::User)),
        "tried again by the person"
    );
}

#[tokio::test]
async fn a_full_disk_is_said_and_not_tried_again_by_itself() {
    let mut fixture = fixture().await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude().await;
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(result(
            "Error: ENOSPC: no space left on device, write",
            true,
        ))
        .await;
    claude.exit(1).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Failed)
        .await;
    let job = fixture.team.job(&id).unwrap();
    assert_eq!(job.note_kind, Some(cm_proto::TeamNoteKind::DiskFull));
    assert!(
        job.note
            .as_deref()
            .is_some_and(|note| note.contains("Lucky's sandbox has no disk space")),
        "{:?}",
        job.note
    );
    assert_eq!(fixture.team.board().get(&id).unwrap().retries, 0);
    fixture.rested().await;
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(400),
            fixture.claudes.recv()
        )
        .await
        .is_err(),
        "not tried again by itself"
    );
}

/// The daemon kept no count of its tries across a restart (each loaded task started at none),
/// and forgot them once it gave up: the history keeps them now.
#[tokio::test]
async fn tries_made_by_itself_still_count_after_a_restart_and_after_giving_up() {
    let mut fixture = fixture().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    let id = fixture.one_task().await;
    fixture.team.schedule().await;
    for _ in 2..=4 {
        let mut claude = fixture.next_claude().await;
        // As each restart loads it.
        fixture.team.board().get_mut(&id).unwrap().retries = 0;
        fail_at_start(&mut claude).await;
        fixture
            .until(&id, |job| job.state == TeamJobState::Queued)
            .await;
        fixture.rested().await;
    }
    let mut claude = fixture.next_claude().await;
    fixture.team.board().get_mut(&id).unwrap().retries = 0;
    fail_at_start(&mut claude).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Failed)
        .await;
    assert!(
        matches!(
            fixture.note(&id).await,
            Some(Note::GaveUp { attempts: 4, .. })
        ),
        "{:?}",
        fixture.note(&id).await
    );
    // Its tries are used up: a sign-in coming back does not start another.
    let refused = fixture.team.retry_by(&id, None).await.unwrap_err();
    assert!(
        matches!(&refused, crate::team::jobs::Refusal::NotNow(why) if why.contains("as often as it may")),
        "{refused:?}"
    );
}
