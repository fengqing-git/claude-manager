//! A member's turn on a task as its history tells it, and what each credit records
//! (`docs/team-dispatch.md`〈記給誰、記什麼〉).
// The team fixture's paths are a Mac's.
#![cfg(unix)]

use cm_proto::{
    ProfileClass, TeamAttempt, TeamAttemptCause, TeamCheck, TeamCheckAction, TeamCheckOutcome,
    TeamEscalated, TeamHistoryEntry, TeamJobState, TeamReview, TeamReviewTarget, TeamSpeaker,
    TeamVerdict, TeamWork, TeamWorker, WorkKind,
};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::*;
use crate::team::roles::pack::tests::role_task;
use crate::team::tests::fixture;

const A: &str = "a0aaa";
const B: &str = "a0bbb";

fn at(minute: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_mins(minute)
}

fn agent(id: &str) -> TeamWorker {
    TeamWorker {
        helper: None,
        agent: Some(id.into()),
        name: id.into(),
    }
}

fn ran(worker: TeamWorker, from: i64, to: i64) -> TeamHistoryEntry {
    TeamHistoryEntry::Attempt(Box::new(TeamAttempt {
        worker,
        cause: TeamAttemptCause::Task,
        answers: None,
        by: None,
        session: None,
        branch: String::new(),
        base: String::new(),
        head: None,
        started_at: at(from),
        ended_at: at(to),
        outcome: TeamJobState::Review,
        note: None,
        note_kind: None,
        report: None,
        changed_files: None,
        diff_stat: None,
        commits: Vec::new(),
        worked_seconds: 0,
        tokens: None,
    }))
}

fn review(verdict: TeamVerdict, by: TeamSpeaker) -> TeamHistoryEntry {
    TeamHistoryEntry::Review(TeamReview {
        round: 1,
        by,
        verdict,
        text: String::new(),
        commit: None,
        at: at(0),
    })
}

fn accepted() -> TeamHistoryEntry {
    review(TeamVerdict::Accepted, TeamSpeaker::Leader)
}

fn sent_back(by: TeamSpeaker) -> TeamHistoryEntry {
    review(TeamVerdict::SentBack, by)
}

fn check(outcome: TeamCheckOutcome) -> TeamHistoryEntry {
    TeamHistoryEntry::Check(TeamCheck {
        id: Some("default".into()),
        command: "make test".into(),
        outcome,
        exit_code: Some(1),
        output: String::new(),
        streak: 1,
        action: TeamCheckAction::SentBack,
        started_at: at(0),
        ended_at: at(0),
    })
}

fn escalated(level: u8, from: TeamWorker) -> TeamHistoryEntry {
    TeamHistoryEntry::Escalated(TeamEscalated {
        level,
        rejections: 2,
        from,
        at: at(0),
    })
}

fn a() -> WorkerKey {
    WorkerKey::Agent(A.into())
}

fn turn_of(entries: &[TeamHistoryEntry], credit: Credit) -> Turn {
    turn(entries, &a(), None, credit).expect("A ran it")
}

#[test]
fn a_task_accepted_at_once_is_a_first_pass_with_its_run_time() {
    let entries = [ran(agent(A), 0, 20), accepted()];
    let got = turn_of(&entries, Credit::Accepted);
    assert_eq!(
        got,
        Turn {
            rounds: 1,
            has_failed_check: false,
            seconds: 1200,
            is_credited: false,
        }
    );
    let delta = delta(
        &a(),
        ProfileClass::Codex,
        WorkKind::Algorithm,
        Credit::Accepted,
        &got,
        at(30),
    );
    assert_eq!(delta.class, "codex");
    assert_eq!(delta.kind, "algorithm");
    assert!(delta.is_accepted && delta.is_first_pass);
    assert_eq!((delta.rounds, delta.seconds), (1, 1200));
}

#[test]
fn a_send_back_by_anyone_or_a_failed_check_is_no_first_pass() {
    for by in [
        TeamSpeaker::Leader,
        TeamSpeaker::Reviewer,
        TeamSpeaker::Check,
    ] {
        let entries = [
            ran(agent(A), 0, 10),
            sent_back(by),
            ran(agent(A), 20, 30),
            accepted(),
        ];
        let got = turn_of(&entries, Credit::Accepted);
        assert_eq!((got.rounds, got.seconds), (2, 1200), "{by:?}");
        let delta = delta(
            &a(),
            ProfileClass::Codex,
            WorkKind::Algorithm,
            Credit::Accepted,
            &got,
            at(30),
        );
        assert!(!delta.is_first_pass);
    }
    for outcome in [TeamCheckOutcome::Failed, TeamCheckOutcome::TimedOut] {
        let entries = [ran(agent(A), 0, 10), check(outcome), accepted()];
        let got = turn_of(&entries, Credit::Accepted);
        assert_eq!(got.rounds, 1);
        assert!(got.has_failed_check, "{outcome:?}");
    }
    let passed = [
        ran(agent(A), 0, 10),
        check(TeamCheckOutcome::DidNotRun),
        accepted(),
    ];
    assert!(!turn_of(&passed, Credit::Accepted).has_failed_check);
}

#[test]
fn escalations_are_failures_without_time_for_the_member_they_count_for() {
    // Level 2: sent back twice, handed away; the history holds no escalation yet.
    let entries = [
        ran(agent(A), 0, 10),
        sent_back(TeamSpeaker::Leader),
        ran(agent(A), 20, 30),
        sent_back(TeamSpeaker::Leader),
    ];
    let got = turn_of(&entries, Credit::EscalatedAway);
    assert_eq!(got.rounds, 3);
    let delta = delta(
        &a(),
        ProfileClass::Codex,
        WorkKind::Algorithm,
        Credit::EscalatedAway,
        &got,
        at(40),
    );
    assert!(!delta.is_accepted && !delta.is_first_pass);
    assert_eq!((delta.rounds, delta.seconds), (3, 0));

    // Level 3 for B, who took it over: only B's turn counts.
    let b = WorkerKey::Agent(B.into());
    let entries = [
        ran(agent(A), 0, 10),
        sent_back(TeamSpeaker::Leader),
        sent_back(TeamSpeaker::Leader),
        escalated(2, agent(A)),
        ran(agent(B), 50, 60),
        sent_back(TeamSpeaker::User),
        ran(agent(B), 70, 80),
        sent_back(TeamSpeaker::User),
    ];
    let got = turn(&entries, &b, Some(&a()), Credit::FailedEscalated).unwrap();
    assert_eq!((got.rounds, got.seconds), (3, 1200));
    assert!(!got.is_credited);
}

#[test]
fn a_turn_is_credited_once_and_starts_again_with_a_new_member() {
    // Accepted, sent back, accepted again: that turn counted already.
    let entries = [
        ran(agent(A), 0, 10),
        accepted(),
        sent_back(TeamSpeaker::Leader),
        ran(agent(A), 20, 30),
        accepted(),
    ];
    assert!(turn_of(&entries, Credit::Accepted).is_credited);
    // Failed at level 3, tried again by the person, then accepted: the same turn.
    let entries = [
        ran(agent(A), 0, 10),
        escalated(3, agent(A)),
        ran(agent(A), 20, 30),
        accepted(),
    ];
    assert!(turn_of(&entries, Credit::Accepted).is_credited);
    // B ran it in between: A's turn starts again at A's next run.
    let entries = [
        ran(agent(A), 0, 10),
        sent_back(TeamSpeaker::Leader),
        ran(agent(B), 20, 30),
        accepted(),
        sent_back(TeamSpeaker::Leader),
        ran(agent(A), 40, 45),
        accepted(),
    ];
    let got = turn_of(&entries, Credit::Accepted);
    assert_eq!((got.rounds, got.seconds, got.is_credited), (1, 300, false));
    // Handed away from A at level 2 and back to A with nobody else running it: a new turn.
    let entries = [
        ran(agent(A), 0, 10),
        sent_back(TeamSpeaker::Leader),
        sent_back(TeamSpeaker::Leader),
        escalated(2, agent(A)),
        ran(agent(A), 40, 50),
        accepted(),
    ];
    let back = turn(&entries, &a(), Some(&a()), Credit::Accepted).unwrap();
    assert_eq!((back.rounds, back.seconds), (1, 600));
    // Kept at level 2 for want of anyone else: the same turn goes on.
    let stayed = turn(&entries, &a(), None, Credit::Accepted).unwrap();
    assert_eq!((stayed.rounds, stayed.seconds), (3, 1200));
    // Never ran it: nothing.
    assert_eq!(turn(&[accepted()], &a(), None, Credit::Accepted), None);
}

/// The fixture's task on Lucky, of `kind` when given, with its member's run in the history.
async fn ran_task(fixture: &crate::team::tests::Fixture, id: &str, kind: Option<WorkKind>) {
    role_task(fixture, id).await;
    fixture
        .team
        .change(id, false, |entry| {
            let place = entry.job.place.as_mut().unwrap();
            place.work = kind.map(|kind| TeamWork {
                kind: Some(kind),
                ..TeamWork::default()
            });
            entry.job.model = Some("claude-sonnet-4-5".into());
        })
        .await;
    let lucky = TeamWorker {
        helper: Some(fixture.helper),
        agent: None,
        name: "Lucky".into(),
    };
    fixture.team.add_history(id, ran(lucky, 0, 15)).await;
    fixture.team.add_history(id, accepted()).await;
}

async fn records(fixture: &crate::team::tests::Fixture) -> Vec<cm_store::TeamOutcomeRecord> {
    fixture
        .store
        .call(|store| store.team_outcomes())
        .await
        .unwrap()
}

#[tokio::test]
async fn an_accepted_task_counts_for_its_member_on_the_class_of_the_model_it_ran() {
    let fixture = fixture().await;
    ran_task(&fixture, "t0001", Some(WorkKind::Algorithm)).await;
    fixture.team.credit_outcome("t0001", Credit::Accepted).await;
    let kept = records(&fixture).await;
    assert_eq!(kept.len(), 1);
    let record = &kept[0];
    assert_eq!(
        record.worker,
        cm_store::TeamWorkerRecord::Account(fixture.helper)
    );
    assert_eq!(record.class, "claude_sonnet", "the model its run reported");
    assert_eq!(record.kind, "algorithm");
    assert_eq!(record.count, 1);
    assert_eq!(record.first_pass, cm_store::OUTCOME_UNIT);
    assert_eq!(record.seconds, 900);
    // Sent back after it was accepted, and accepted or escalated again: one turn, one credit.
    fixture
        .team
        .add_history("t0001", sent_back(TeamSpeaker::Leader))
        .await;
    fixture.team.add_history("t0001", accepted()).await;
    fixture.team.credit_outcome("t0001", Credit::Accepted).await;
    fixture
        .team
        .credit_outcome("t0001", Credit::EscalatedAway)
        .await;
    assert_eq!(records(&fixture).await[0].count, 1);
}

#[tokio::test]
async fn review_tasks_tasks_without_a_kind_and_old_tasks_count_for_nothing() {
    let fixture = fixture().await;
    ran_task(&fixture, "t0001", None).await;
    ran_task(&fixture, "t0002", Some(WorkKind::Review)).await;
    ran_task(&fixture, "t0003", Some(WorkKind::Docs)).await;
    fixture
        .team
        .change("t0002", false, |entry| {
            entry.job.place.as_mut().unwrap().flow.reviews = Some(TeamReviewTarget {
                job: "t0001".into(),
                round: 1,
            });
        })
        .await;
    fixture
        .team
        .change("t0003", false, |entry| {
            entry.job.place.as_mut().unwrap().is_legacy = true;
        })
        .await;
    for id in ["t0001", "t0002", "t0003", "t0404"] {
        fixture.team.credit_outcome(id, Credit::Accepted).await;
    }
    assert!(records(&fixture).await.is_empty());
}

#[tokio::test]
async fn the_record_is_kept_before_anyone_hears_the_task_was_accepted() {
    let fixture = fixture().await;
    role_task(&fixture, "t0001").await;
    fixture
        .team
        .change("t0001", false, |entry| {
            entry.job.state = TeamJobState::Review;
            entry.wish = None;
            if let Some(place) = entry.job.place.as_mut() {
                place.work = Some(TeamWork {
                    kind: Some(WorkKind::Docs),
                    ..TeamWork::default()
                });
            }
        })
        .await;
    let lucky = TeamWorker {
        helper: Some(fixture.helper),
        agent: None,
        name: "Lucky".into(),
    };
    fixture.team.add_history("t0001", ran(lucky, 0, 15)).await;
    // The app reads the records again as soon as it hears the task is done.
    let mut events = fixture.events.subscribe();
    let store = fixture.store.clone();
    let heard = tokio::spawn(async move {
        loop {
            match events.recv().await {
                Ok(cm_proto::Event::TeamJob(job))
                    if job.id == "t0001" && job.state == TeamJobState::Done =>
                {
                    let kept = store.call(|store| store.team_outcomes()).await;
                    return kept.map_or(0, |kept| kept.len());
                }
                Ok(_) => {}
                Err(_) => return 0,
            }
        }
    });
    fixture
        .team
        .accept("t0001", None, TeamSpeaker::User)
        .await
        .expect("accepted");
    assert_eq!(heard.await.expect("heard"), 1);
}
