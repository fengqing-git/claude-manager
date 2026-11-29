//! Work orders end to end: tasks queue, the scheduler starts them under the limits, runs end
//! in review, the main account accepts or sends back, urgent tasks take a place, the factory
//! switch holds everything, and a restart keeps the queue. Lucky is the only account the
//! repository is shared with, and takes one task at a time unless a test says otherwise.

use cm_proto::{
    Signal, TeamAttemptCause, TeamHistoryEntry, TeamJobState, TeamNewTask, TeamPriority,
    TeamSpeaker, TeamVerdict, TeamWaitReason,
};
use serde_json::json;

use super::limits::set_task_limit;
use super::{Fixture, SESSION, fixture, result};
use crate::team::testing::FakeClaude;

fn task(title: &str, priority: TeamPriority) -> TeamNewTask {
    TeamNewTask {
        title: title.into(),
        task: format!("Do {title}"),
        criteria: None,
        priority: Some(priority),
        risk: None,
        eligibility: None,
        depends_on: Vec::new(),
        base: None,
        model: None,
        effort: None,
        timeout_minutes: None,
        work: None,
        role: None,
    }
}

impl Fixture {
    async fn queue(&self, tasks: Vec<TeamNewTask>) -> Vec<String> {
        let folder = self.repo.join("src");
        self.team
            .create_tasks(
                self.main,
                folder.to_str().unwrap(),
                tasks,
                TeamSpeaker::Leader,
            )
            .await
            .unwrap()
            .into_iter()
            .map(|job| job.id)
            .collect()
    }

    /// The next run: it reads what it was given and says its session started.
    async fn next_run(&mut self) -> (FakeClaude, String) {
        let mut claude = self.claudes.recv().await.unwrap();
        let input = claude.read_input().await;
        claude
            .say(json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1"}))
            .await;
        (claude, input)
    }

    fn state(&self, id: &str) -> TeamJobState {
        self.team.job(id).unwrap().state
    }

    fn waiting(&self, id: &str) -> Option<TeamWaitReason> {
        self.team
            .job(id)
            .unwrap()
            .waiting
            .map(|waiting| waiting.reason)
    }
}

async fn report(claude: &FakeClaude, text: &str) {
    claude.say(result(text, false)).await;
    claude.exit(0).await;
}

#[tokio::test]
async fn queued_tasks_start_by_priority_and_wait_for_review() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    fixture.team.start_scheduler();
    let mut second = task("two", TeamPriority::High);
    second.criteria = Some("Tests pass".into());
    let ids = fixture
        .queue(vec![task("one", TeamPriority::Low), second])
        .await;
    let numbers: Vec<u32> = ids
        .iter()
        .map(|id| fixture.team.job(id).unwrap().number)
        .collect();
    assert_eq!(numbers, [1, 2], "numbered in order, per main account");

    let (claude, input) = fixture.next_run().await;
    assert_eq!(input, "Do two\n\n## Acceptance criteria\n\nTests pass");
    assert_eq!(fixture.state(&ids[1]), TeamJobState::Working);
    let job = fixture.team.job(&ids[1]).unwrap();
    assert_eq!(job.branch, format!("cm/lucky/{}", ids[1]));
    assert_eq!(job.helper, Some(fixture.helper));
    fixture
        .until(&ids[0], |job| {
            job.waiting.as_ref().map(|waiting| waiting.reason) == Some(TeamWaitReason::WorkersBusy)
        })
        .await;

    report(&claude, "## Done\nTwo is done").await;
    fixture
        .until(&ids[1], |job| job.state == TeamJobState::Review)
        .await;
    // Its place goes to the next task.
    let (first, input) = fixture.next_run().await;
    assert_eq!(input, "Do one");

    let accepted = fixture
        .team
        .accept(&ids[1], Some("Merged".into()), TeamSpeaker::Leader)
        .await
        .unwrap();
    assert_eq!(accepted.state, TeamJobState::Done);
    let history = fixture.team.history(&ids[1]).await.unwrap();
    assert_eq!(history.task, "Do two");
    assert_eq!(history.criteria.as_deref(), Some("Tests pass"));
    let kinds: Vec<&str> = history
        .entries
        .iter()
        .map(|entry| match entry {
            TeamHistoryEntry::Created(_) => "created",
            TeamHistoryEntry::Attempt(_) => "attempt",
            TeamHistoryEntry::Review(_) => "review",
            TeamHistoryEntry::Reassigned(_) => "reassigned",
            TeamHistoryEntry::Question { .. } => "question",
            TeamHistoryEntry::Answer(_) => "answer",
            TeamHistoryEntry::Check(_) => "check",
            TeamHistoryEntry::Retry(_) => "retry",
            TeamHistoryEntry::Cancelled(_) => "cancelled",
            TeamHistoryEntry::CrossReview(_) => "cross_review",
            TeamHistoryEntry::Escalated(_) => "escalated",
            TeamHistoryEntry::Merge(_) => "merge",
        })
        .collect();
    assert_eq!(kinds, ["created", "attempt", "review"]);
    let TeamHistoryEntry::Attempt(attempt) = &history.entries[1] else {
        panic!("an attempt");
    };
    assert_eq!(attempt.cause, TeamAttemptCause::Task);
    assert_eq!(attempt.outcome, TeamJobState::Review);
    assert_eq!(attempt.session.as_deref(), Some(SESSION));
    assert_eq!(attempt.report.as_deref(), Some("## Done\nTwo is done"));
    let TeamHistoryEntry::Review(review) = &history.entries[2] else {
        panic!("a review");
    };
    assert_eq!(
        (review.round, review.verdict, review.text.as_str()),
        (1, TeamVerdict::Accepted, "Merged")
    );
    report(&first, "One is done").await;
    fixture
        .until(&ids[0], |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test]
async fn a_task_sent_back_goes_on_in_the_same_conversation() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (job, claude) = fixture.started(json!({})).await;
    report(&claude, "## Done\nFixed it").await;
    assert_eq!(fixture.waited(&job).await["state"], "review");

    let sent = fixture
        .team
        .send_back(
            &job,
            "- The null check is missing\n- Add a test".into(),
            TeamSpeaker::Leader,
        )
        .await
        .unwrap();
    assert_eq!(sent.round, 1);
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(
        again.option("--resume"),
        Some(SESSION),
        "the same conversation"
    );
    assert_eq!(again.account, fixture.helper, "the same worker");
    let message = again.read_input().await;
    assert!(
        message.starts_with("[Changes requested by the main account - review 1]"),
        "{message}"
    );
    assert!(
        message.contains("> - The null check is missing\n> - Add a test"),
        "{message}"
    );
    assert!(message.contains(&format!("cm/lucky/{job}")), "{message}");
    report(&again, "1. Added the null check\n2. Added a test").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;

    let history = fixture.team.history(&job).await.unwrap();
    let attempts: Vec<_> = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Attempt(attempt) => Some(attempt),
            _ => None,
        })
        .collect();
    assert_eq!(attempts.len(), 2);
    assert_eq!(
        (attempts[1].cause, attempts[1].answers),
        (TeamAttemptCause::Fix, Some(1))
    );
    let reviews = history
        .entries
        .iter()
        .filter(|entry| matches!(entry, TeamHistoryEntry::Review(review) if review.verdict == TeamVerdict::SentBack))
        .count();
    assert_eq!(reviews, 1);
    assert!(
        fixture
            .team
            .send_back(&job, "   ".into(), TeamSpeaker::Leader)
            .await
            .is_err(),
        "feedback is required"
    );
}

#[tokio::test]
async fn a_failed_task_tried_again_goes_on_without_a_review_round() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (job, claude) = fixture.started(json!({})).await;
    claude
        .say(result("Invalid API key · Please run /login", true))
        .await;
    claude.exit(1).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Failed)
        .await;
    let refused = fixture.team.retry("nope").await;
    assert!(refused.is_err());

    // Failing at once rests Lucky, but the person asked for it now.
    fixture.team.retry(&job).await.unwrap();
    let asked = fixture.team.history(&job).await.unwrap();
    assert!(
        matches!(
            asked.entries.last(),
            Some(TeamHistoryEntry::Retry(retry)) if retry.by == Some(TeamSpeaker::User)
        ),
        "shown at once: {:?}",
        asked.entries.last()
    );
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(
        again.option("--resume"),
        Some(SESSION),
        "the same conversation"
    );
    assert_eq!(again.account, fixture.helper, "the same worker");
    let message = again.read_input().await;
    assert!(
        message.starts_with("[Trying again after the last run stopped]"),
        "{message}"
    );
    assert!(message.contains("is not signed in"), "{message}");
    assert!(
        message.ends_with("Continue from where you left off, in the same worktree and branch."),
        "{message}"
    );
    assert!(!message.contains("Changes requested"), "{message}");
    let running = fixture.team.job(&job).unwrap();
    assert_eq!(running.note_kind, None, "the old note is gone");
    report(&again, "## Done\nFixed it").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(fixture.team.job(&job).unwrap().round, 0, "no review round");

    let history = fixture.team.history(&job).await.unwrap();
    let causes: Vec<_> = history
        .entries
        .iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Attempt(attempt) => {
                Some((attempt.cause, attempt.by, attempt.outcome))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        causes,
        [
            (TeamAttemptCause::Task, None, TeamJobState::Failed),
            (
                TeamAttemptCause::Retry,
                Some(TeamSpeaker::User),
                TeamJobState::Review
            ),
        ]
    );
    let first = history.entries.iter().find_map(|entry| match entry {
        TeamHistoryEntry::Attempt(attempt) => Some(attempt),
        _ => None,
    });
    assert_eq!(
        first.and_then(|attempt| attempt.note_kind),
        Some(cm_proto::TeamNoteKind::SignedOut),
        "what its note is about"
    );
    assert!(
        !history
            .entries
            .iter()
            .any(|entry| matches!(entry, TeamHistoryEntry::Review(_))),
        "trying again is not a review"
    );
    assert!(
        fixture.team.retry(&job).await.is_err(),
        "a task waiting for review is sent back instead"
    );
}

#[tokio::test]
async fn a_task_waits_until_its_dependency_is_accepted() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let mut later = task("later", TeamPriority::Urgent);
    later.depends_on = vec!["#1".into()];
    let ids = fixture
        .queue(vec![task("first", TeamPriority::Normal), later])
        .await;
    assert_eq!(fixture.waiting(&ids[1]), Some(TeamWaitReason::Dependencies));
    let (claude, input) = fixture.next_run().await;
    assert_eq!(input, "Do first");
    report(&claude, "First is done").await;
    fixture
        .until(&ids[0], |job| job.state == TeamJobState::Review)
        .await;
    fixture.team.schedule().await;
    assert_eq!(
        fixture.state(&ids[1]),
        TeamJobState::Queued,
        "a report is not an acceptance"
    );
    fixture
        .team
        .accept(&ids[0], None, TeamSpeaker::User)
        .await
        .unwrap();
    let (_claude, input) = fixture.next_run().await;
    assert_eq!(input, "Do later");
}

#[tokio::test]
async fn an_urgent_task_takes_the_place_of_a_running_one_that_goes_on_later() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    fixture.team.start_scheduler();
    let (job, mut claude) = fixture.started(json!({})).await;
    let urgent = fixture
        .queue(vec![task("hotfix", TeamPriority::Urgent)])
        .await
        .remove(0);
    assert_eq!(
        claude.signal().await,
        Some(Signal::Int),
        "paused, not cancelled"
    );
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let note = fixture.team.job(&job).unwrap().note.unwrap();
    assert!(note.contains("urgent task \"hotfix\""), "{note}");
    assert!(!note.contains("T-0002"), "numbers are never shown: {note}");

    let (hotfix, input) = fixture.next_run().await;
    assert_eq!(input, "Do hotfix");
    report(&hotfix, "Hotfix done").await;
    fixture
        .until(&urgent, |job| job.state == TeamJobState::Review)
        .await;
    let mut resumed = fixture.claudes.recv().await.unwrap();
    assert_eq!(resumed.option("--resume"), Some(SESSION));
    assert_eq!(
        resumed.read_input().await,
        "Continue the task you were working on."
    );
    fixture
        .until(&job, |job| job.state == TeamJobState::Working)
        .await;
}

#[tokio::test]
async fn a_paused_factory_starts_nothing_until_it_runs_again() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let main = fixture.main;
    fixture
        .store
        .call(move |store| store.set_team_factory(main, false))
        .await
        .unwrap();
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "queued");
    assert_eq!(answer["waiting"], "factory_paused");
    assert!(answer["number"].as_str().unwrap().starts_with("T-"));
    let job = answer["job"].as_str().unwrap().to_owned();
    assert!(fixture.claudes.try_recv().is_err());

    fixture
        .store
        .call(move |store| store.set_team_factory(main, true))
        .await
        .unwrap();
    fixture.team.factory_switched(main, true);
    let (_claude, input) = fixture.next_run().await;
    assert_eq!(input, "Fix the login test");
    fixture
        .until(&job, |job| job.state == TeamJobState::Working)
        .await;
}

#[tokio::test]
async fn delegating_beyond_the_limit_queues_instead_of_refusing() {
    let mut fixture = fixture().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    let (_first, _claude) = fixture.started(json!({})).await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Another one", "title": "Another"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    assert_eq!(answer["state"], "queued");
    assert_eq!(answer["waiting"], "workers_busy");
}

#[tokio::test]
async fn the_queue_survives_a_restart_and_running_tasks_go_on() {
    let mut fixture = fixture().await;
    set_task_limit(&fixture, fixture.helper, Some(1)).await;
    let (running, _claude) = fixture.started(json!({})).await;
    let waiting = fixture
        .queue(vec![task("later", TeamPriority::High)])
        .await
        .remove(0);
    // The daemon goes away without stopping anything.
    let (linux, _claudes) = super::super::testing::FakeLinux::new();
    let team = super::super::Team::new(
        fixture.store.clone(),
        fixture.events.clone(),
        fixture.instances.clone(),
        linux,
        crate::team::testing::computer(&fixture.root),
        Box::new(|| cm_model::Language::En),
    );
    team.recover().await;
    let restored = team.job(&waiting).unwrap();
    assert_eq!(
        (restored.state, restored.priority, restored.number),
        (TeamJobState::Queued, TeamPriority::High, 2)
    );
    let interrupted = team.job(&running).unwrap();
    assert_eq!(
        interrupted.state,
        TeamJobState::Queued,
        "it goes on by itself"
    );
    assert!(
        interrupted
            .note
            .unwrap()
            .contains("goes on in the same conversation"),
        "{running}"
    );
    let history = team.history(&waiting).await.unwrap();
    assert_eq!(history.task, "Do later");
}

#[tokio::test]
async fn a_dependency_that_will_not_be_accepted_blocks_and_is_told_once() {
    let fixture = fixture().await;
    let main = fixture.main;
    fixture
        .store
        .call(move |store| store.set_team_factory(main, false))
        .await
        .unwrap();
    let mut later = task("later", TeamPriority::Normal);
    later.depends_on = vec!["#1".into()];
    let ids = fixture
        .queue(vec![task("first", TeamPriority::Normal), later])
        .await;
    fixture
        .team
        .cancel(&ids[0], TeamSpeaker::User)
        .await
        .unwrap();
    fixture.team.schedule().await;
    fixture.team.schedule().await;
    let waiting = fixture.team.job(&ids[1]).unwrap().waiting.unwrap();
    assert_eq!(waiting.reason, TeamWaitReason::DependencyDropped);
    assert_eq!(waiting.jobs, [ids[0].clone()]);
    let told: Vec<_> = fixture
        .team
        .notifications()
        .await
        .into_iter()
        .filter(|note| note.job == ids[1])
        .collect();
    assert_eq!(told.len(), 1, "once: {told:?}");
    assert!(
        told[0].text.starts_with("It cannot start"),
        "{}",
        told[0].text
    );
    // The person reads it too: the task it waits on by its title, never its number.
    assert!(
        told[0].text.contains("depends on \"first\" (cancelled)"),
        "{}",
        told[0].text
    );
    assert!(!told[0].text.contains("T-0"), "{}", told[0].text);

    // Removing it from the list lets it wait as usual.
    fixture
        .team
        .update_task(cm_proto::UpdateTeamTask {
            job: ids[1].clone(),
            title: None,
            task: None,
            criteria: None,
            priority: None,
            eligibility: None,
            depends_on: Some(Vec::new()),
            risk: None,
            folder: None,
            role: None,
            work: None,
        })
        .await
        .unwrap();
    fixture.team.schedule().await;
    assert_eq!(
        fixture.team.job(&ids[1]).unwrap().waiting.unwrap().reason,
        TeamWaitReason::FactoryPaused
    );
}

#[tokio::test]
async fn an_accepted_dependency_that_is_deleted_still_counts() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let mut later = task("later", TeamPriority::Low);
    later.depends_on = vec!["#1".into()];
    let ids = fixture
        .queue(vec![task("first", TeamPriority::Normal), later])
        .await;
    let (claude, _) = fixture.next_run().await;
    report(&claude, "## Done\nDone").await;
    fixture
        .until(&ids[0], |job| job.state == TeamJobState::Review)
        .await;
    fixture
        .team
        .accept(&ids[0], None, TeamSpeaker::User)
        .await
        .unwrap();
    let deleted = fixture
        .team
        .delete(cm_proto::DeleteTeamJobs {
            jobs: vec![ids[0].clone()],
            cancel: false,
            clean: false,
            force: false,
        })
        .await
        .unwrap();
    assert_eq!(deleted.deleted, [ids[0].clone()]);
    assert!(fixture.team.job(&ids[0]).is_none());
    assert!(
        fixture.team.job(&ids[1]).unwrap().depends_on.is_empty(),
        "the accepted one is no longer waited for"
    );
    let (_claude, input) = fixture.next_run().await;
    assert_eq!(input, "Do later");
}

#[tokio::test]
async fn a_task_without_a_worktree_moves_to_another_folder_and_starts_there() {
    let fixture = fixture().await;
    let main = fixture.main;
    fixture
        .store
        .call(move |store| store.set_team_factory(main, false))
        .await
        .unwrap();
    let other = fixture.root.join("plain");
    std::fs::create_dir_all(other.join(".git")).unwrap();
    let ids = fixture
        .queue(vec![task("move me", TeamPriority::Normal)])
        .await;
    // It failed before a worktree was made: its folder was not valid.
    let helper = fixture.helper;
    fixture
        .team
        .change(&ids[0], true, |entry| {
            entry.job.state = TeamJobState::Failed;
            entry.job.helper = Some(helper);
            entry.note = Some(crate::team::note::Note::InvalidFolder);
        })
        .await;
    let update = |folder: &std::path::Path| cm_proto::UpdateTeamTask {
        job: ids[0].clone(),
        title: None,
        task: None,
        criteria: None,
        priority: None,
        eligibility: None,
        depends_on: None,
        risk: None,
        folder: Some(folder.display().to_string()),
        role: None,
        work: None,
    };
    let moved = fixture.team.update_task(update(&other)).await.unwrap();
    assert_eq!(moved.folder, other.display().to_string());
    assert_eq!(moved.helper, None, "anyone eligible may take it");
    assert!(
        fixture
            .team
            .update_task(update(&fixture.root.join("elsewhere")))
            .await
            .is_err(),
        "only a folder shared with the main account"
    );
    let retried = fixture.team.retry(&ids[0]).await.unwrap();
    assert_eq!(retried.state, TeamJobState::Queued);
    assert!(retried.worktree.is_empty(), "it starts afresh");
}

#[tokio::test]
async fn a_task_with_a_worktree_keeps_its_folder() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    claude.say(result("TypeError: x is undefined", true)).await;
    claude.exit(1).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Failed)
        .await;
    let other = fixture.root.join("plain");
    std::fs::create_dir_all(other.join(".git")).unwrap();
    let refused = fixture
        .team
        .update_task(cm_proto::UpdateTeamTask {
            job: job.clone(),
            title: None,
            task: None,
            criteria: None,
            priority: None,
            eligibility: None,
            depends_on: None,
            risk: None,
            folder: Some(other.display().to_string()),
            role: None,
            work: None,
        })
        .await
        .unwrap_err();
    let crate::team::jobs::Refusal::NotNow(why) = refused else {
        panic!("refused for a reason");
    };
    assert!(why.contains("worktree"), "{why}");
}

#[tokio::test]
async fn a_run_keeps_the_tokens_its_worker_reported() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (job, claude) = fixture.started(json!({})).await;
    claude
        .say(
            json!({"type": "result", "subtype": "success", "is_error": false,
            "result": "## Done\nFixed", "session_id": SESSION,
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 7}}),
        )
        .await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let history = fixture.team.history(&job).await.unwrap();
    let tokens = history.entries.iter().find_map(|entry| match entry {
        TeamHistoryEntry::Attempt(attempt) => Some(attempt.tokens),
        _ => None,
    });
    assert_eq!(
        tokens,
        Some(Some(cm_proto::TeamTokens {
            input: 100,
            output: 7
        }))
    );
}

#[tokio::test]
async fn a_running_task_shows_it_is_being_cancelled() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let cancelling = fixture.team.cancel(&job, TeamSpeaker::User).await.unwrap();
    assert!(cancelling.cancelling);
    assert_ne!(cancelling.state, TeamJobState::Cancelled);
    claude.signal().await;
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Cancelled)
        .await;
    let cancelled = fixture.team.job(&job).unwrap();
    assert!(!cancelled.cancelling);
    let history = fixture.team.history(&job).await.unwrap();
    assert!(history.entries.iter().any(|entry| matches!(
        entry,
        TeamHistoryEntry::Cancelled(cancel) if cancel.by == TeamSpeaker::User
    )));
}

#[tokio::test]
async fn cancelling_a_waiting_task_keeps_who_did_it() {
    let fixture = fixture().await;
    let main = fixture.main;
    fixture
        .store
        .call(move |store| store.set_team_factory(main, false))
        .await
        .unwrap();
    let ids = fixture
        .queue(vec![task("waits", TeamPriority::Normal)])
        .await;
    fixture
        .team
        .cancel(&ids[0], TeamSpeaker::User)
        .await
        .unwrap();
    let history = fixture.team.history(&ids[0]).await.unwrap();
    assert!(
        matches!(
            history.entries.last(),
            Some(TeamHistoryEntry::Cancelled(cancelled)) if cancelled.by == TeamSpeaker::User
        ),
        "{:?}",
        history.entries
    );
    let told = fixture.team.notifications().await;
    assert!(
        told.iter().any(
            |note| note.job == ids[0] && note.kind == cm_proto::TeamNotificationKind::Cancelled
        ),
        "{told:?}"
    );
}

#[tokio::test]
async fn removing_a_dropped_dependency_lets_the_task_start_at_once() {
    let mut fixture = fixture().await;
    let main = fixture.main;
    fixture
        .store
        .call(move |store| store.set_team_factory(main, false))
        .await
        .unwrap();
    let mut later = task("later", TeamPriority::Normal);
    later.depends_on = vec!["#1".into()];
    let ids = fixture
        .queue(vec![task("first", TeamPriority::Normal), later])
        .await;
    fixture
        .team
        .cancel(&ids[0], TeamSpeaker::User)
        .await
        .unwrap();
    fixture
        .store
        .call(move |store| store.set_team_factory(main, true))
        .await
        .unwrap();
    fixture.team.start_scheduler();
    fixture
        .until(&ids[1], |job| {
            job.waiting.as_ref().map(|waiting| waiting.reason)
                == Some(TeamWaitReason::DependencyDropped)
        })
        .await;
    let mut events = fixture.events.subscribe();
    let updated = fixture
        .team
        .update_task(cm_proto::UpdateTeamTask {
            job: ids[1].clone(),
            title: None,
            task: None,
            criteria: None,
            priority: None,
            eligibility: None,
            depends_on: Some(Vec::new()),
            risk: None,
            folder: None,
            role: None,
            work: None,
        })
        .await
        .unwrap();
    // Worked out again before the answer: no slow tick to wait for.
    assert_ne!(
        updated.waiting.as_ref().map(|waiting| waiting.reason),
        Some(TeamWaitReason::DependencyDropped),
        "{updated:?}"
    );
    let told = std::iter::from_fn(|| events.try_recv().ok()).any(|event| {
        matches!(&event, cm_proto::Event::TeamJob(job)
            if job.id == ids[1] && job.waiting.as_ref().map(|waiting| waiting.reason)
                != Some(TeamWaitReason::DependencyDropped))
    });
    assert!(told, "clients hear it at once");
    let started = tokio::time::timeout(std::time::Duration::from_secs(2), fixture.claudes.recv())
        .await
        .expect("it starts at once")
        .unwrap();
    assert_eq!(started.account, fixture.helper);
}
