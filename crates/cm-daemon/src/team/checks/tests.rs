//! Project checks end to end: a scripted helper finishes, its Linux answers the check, and the
//! task waits for review or goes back to the same worker.
#![cfg(unix)]

use cm_proto::{
    TeamCheckAction, TeamCheckOutcome, TeamHistoryEntry, TeamJobState, TeamNotificationKind,
    TeamRisk, TeamSpeaker, TeamVerdict,
};
use cm_store::{TeamProjectRecord, TeamReviewPolicyRecord};
use serde_json::json;

use crate::team::Team;
use crate::team::testing::FakeClaude;
use crate::team::tests::{Fixture, SESSION, fixture, result};

async fn with_check(fixture: &Fixture, command: &str) {
    let project = TeamProjectRecord {
        leader: fixture.main,
        folder: fixture.repo.display().to_string(),
        check_command: Some(command.to_owned()),
        check_timeout_minutes: 10,
    };
    fixture
        .store
        .call(move |store| store.set_team_project(&project))
        .await
        .unwrap();
}

/// The run reports and ends.
async fn reports(claude: &FakeClaude, text: &str) {
    claude.say(result(text, false)).await;
    claude.exit(0).await;
}

async fn checks(team: &Team, job: &str) -> Vec<cm_proto::TeamCheck> {
    team.history(job)
        .await
        .unwrap()
        .entries
        .into_iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::Check(check) => Some(check),
            _ => None,
        })
        .collect()
}

fn ran_checks(fixture: &Fixture) -> Vec<(Vec<String>, std::path::PathBuf)> {
    fixture
        .linux
        .programs
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, argv, _)| argv.get(1).is_some_and(|flag| flag == "-lc"))
        .map(|(_, argv, cwd)| (argv.clone(), cwd.clone()))
        .collect()
}

#[tokio::test]
async fn a_task_whose_check_passes_waits_for_review_with_the_checks_word() {
    let mut fixture = fixture().await;
    with_check(&fixture, "just test").await;
    let (job, claude) = fixture.started(json!({})).await;
    reports(&claude, "## What I did\nFixed it").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let worktree = fixture.team.job(&job).unwrap().worktree;
    assert_eq!(
        ran_checks(&fixture),
        [(
            vec!["sh".to_owned(), "-lc".to_owned(), "just test".to_owned()],
            std::path::PathBuf::from(worktree)
        )]
    );
    let checks = checks(&fixture.team, &job).await;
    assert_eq!(checks.len(), 1);
    assert_eq!(checks[0].outcome, TeamCheckOutcome::Passed);
    assert_eq!(checks[0].action, TeamCheckAction::Review);
    assert_eq!(checks[0].exit_code, Some(0));
    let ran_until = fixture
        .team
        .history(&job)
        .await
        .unwrap()
        .entries
        .into_iter()
        .find_map(|entry| match entry {
            TeamHistoryEntry::Attempt(attempt) => Some(attempt.ended_at),
            _ => None,
        })
        .unwrap();
    assert!(
        ran_until <= checks[0].started_at,
        "the run ended before its check: {ran_until} > {}",
        checks[0].started_at
    );
    let notifications = fixture.team.notifications().await;
    assert_eq!(notifications.len(), 1);
    assert_eq!(notifications[0].kind, TeamNotificationKind::Finished);
    assert!(
        notifications[0]
            .text
            .starts_with("Its check `just test` passed.\n\nIts report begins:\n"),
        "{}",
        notifications[0].text
    );
}

#[tokio::test]
async fn a_failing_check_goes_back_to_the_same_worker_without_waking_the_main_account() {
    let mut fixture = fixture().await;
    with_check(&fixture, "just test").await;
    fixture.linux.checks.lock().unwrap().push_back((
        1,
        "\u{1b}[31merror\u{1b}[0m: test login ... FAILED\n".to_owned(),
    ));
    let (job, claude) = fixture.started(json!({})).await;
    reports(&claude, "## What I did\nFixed it").await;
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(again.account, fixture.helper, "the same worker");
    assert_eq!(
        again.option("--resume"),
        Some(SESSION),
        "the same conversation"
    );
    let feedback = again.read_input().await;
    assert!(
        feedback.starts_with("[The automatic check failed - round 1]"),
        "not as a review by the main account: {feedback}"
    );
    assert!(!feedback.contains("Changes requested"), "{feedback}");
    assert!(
        !feedback.contains("\n> "),
        "the check's output is not quoted line by line"
    );
    assert!(feedback.contains("$ just test"), "{feedback}");
    assert!(
        feedback.contains("error: test login ... FAILED"),
        "{feedback}"
    );
    assert!(feedback.contains("exit code 1"), "{feedback}");
    assert!(
        fixture.team.notifications().await.is_empty(),
        "the main account is not woken"
    );
    let task = fixture.team.job(&job).unwrap();
    assert_eq!(task.round, 1);
    let history = fixture.team.history(&job).await.unwrap().entries;
    let check = history
        .iter()
        .position(|entry| matches!(entry, TeamHistoryEntry::Check(check) if check.action == TeamCheckAction::SentBack && check.streak == 1))
        .expect("a check entry");
    assert!(
        history[check..].iter().any(|entry| matches!(entry,
            TeamHistoryEntry::Review(review)
                if review.by == TeamSpeaker::Check && review.verdict == TeamVerdict::SentBack)),
        "{history:?}"
    );
}

#[tokio::test]
async fn the_same_failure_again_and_again_wakes_the_main_account() {
    let mut fixture = fixture().await;
    with_check(&fixture, "cargo test").await;
    let main = fixture.main;
    fixture
        .store
        .call(move |store| {
            store.set_team_review_policy(
                main,
                &TeamReviewPolicyRecord {
                    check_rounds: 2,
                    ..TeamReviewPolicyRecord::default()
                },
            )
        })
        .await
        .unwrap();
    for took in ["0.31s", "0.29s"] {
        fixture
            .linux
            .checks
            .lock()
            .unwrap()
            .push_back((101, format!("test login ... FAILED\nfinished in {took}\n")));
    }
    let (job, claude) = fixture.started(json!({})).await;
    reports(&claude, "## What I did\nFixed it").await;
    let mut again = fixture.claudes.recv().await.unwrap();
    again.read_input().await;
    reports(&again, "## What I did\nFixed it again").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    let checks = checks(&fixture.team, &job).await;
    assert_eq!(
        checks
            .iter()
            .map(|check| (check.streak, check.action))
            .collect::<Vec<_>>(),
        [
            (1, TeamCheckAction::SentBack),
            (2, TeamCheckAction::NeedsYou)
        ]
    );
    let notifications = fixture.team.notifications().await;
    assert_eq!(notifications.len(), 1);
    assert!(
        notifications[0]
            .text
            .starts_with("Its check `cargo test` failed 2 times in a row (exit code 101); it was not sent back again and needs you."),
        "{}",
        notifications[0].text
    );
    assert!(fixture.team.is_needed(&job));
}

#[tokio::test]
async fn without_a_check_a_task_waits_for_review_as_before() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    reports(&claude, "## What I did\nFixed it").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert!(ran_checks(&fixture).is_empty());
    assert!(checks(&fixture.team, &job).await.is_empty());
    let notifications = fixture.team.notifications().await;
    assert!(notifications[0].text.starts_with("## What I did"));
}

#[tokio::test]
async fn a_task_marked_high_risk_keeps_its_mark() {
    let mut fixture = fixture().await;
    let (job, _claude) = fixture.started(json!({})).await;
    let marked = fixture.team.set_risk(&job, TeamRisk::High).await.unwrap();
    assert_eq!(marked.risk, TeamRisk::High);
    let kept = fixture
        .store
        .call(|store| store.team_high_risk_jobs())
        .await
        .unwrap();
    assert_eq!(kept, std::slice::from_ref(&job));
    fixture
        .team
        .change(&job, false, |entry| entry.job.risk = TeamRisk::Normal)
        .await;
    fixture.team.recall_risks().await;
    assert_eq!(fixture.team.job(&job).unwrap().risk, TeamRisk::High);
    fixture.team.set_risk(&job, TeamRisk::Normal).await.unwrap();
    assert!(
        fixture
            .store
            .call(|store| store.team_high_risk_jobs())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(fixture.team.set_risk("nope", TeamRisk::High).await.is_err());
}

#[test]
fn failures_count_back_to_the_last_review_by_a_person_or_the_main_account() {
    use cm_proto::{TeamCheck, TeamReview};
    let check = |outcome, streak| {
        TeamHistoryEntry::Check(TeamCheck {
            id: None,
            command: "t".to_owned(),
            outcome,
            exit_code: Some(1),
            output: String::new(),
            streak,
            action: TeamCheckAction::SentBack,
            started_at: jiff::Timestamp::UNIX_EPOCH,
            ended_at: jiff::Timestamp::UNIX_EPOCH,
        })
    };
    let review = |by| {
        TeamHistoryEntry::Review(TeamReview {
            round: 1,
            by,
            verdict: TeamVerdict::SentBack,
            text: String::new(),
            commit: None,
            at: jiff::Timestamp::UNIX_EPOCH,
        })
    };
    let entries = vec![
        check(TeamCheckOutcome::Failed, 1),
        review(TeamSpeaker::Leader),
        check(TeamCheckOutcome::Failed, 1),
        review(TeamSpeaker::Check),
        check(TeamCheckOutcome::DidNotRun, 0),
        check(TeamCheckOutcome::TimedOut, 2),
        review(TeamSpeaker::Check),
    ];
    let failures = super::failures_since_review(&entries, None);
    assert_eq!(
        failures
            .iter()
            .map(|check| check.streak)
            .collect::<Vec<_>>(),
        [2, 1]
    );
}

#[test]
fn failures_that_differ_only_in_numbers_are_the_same() {
    use super::command::Ran;
    let earlier = cm_proto::TeamCheck {
        id: None,
        command: "t".to_owned(),
        outcome: TeamCheckOutcome::Failed,
        exit_code: Some(1),
        output: "failed after 12.3s\nat line 42".to_owned(),
        streak: 2,
        action: TeamCheckAction::SentBack,
        started_at: jiff::Timestamp::UNIX_EPOCH,
        ended_at: jiff::Timestamp::UNIX_EPOCH,
    };
    let same = Ran {
        outcome: TeamCheckOutcome::Failed,
        exit_code: Some(1),
        output: "failed after 9.8s\nat line 57".to_owned(),
    };
    assert_eq!(
        super::decide(&same, std::slice::from_ref(&earlier), 3),
        (3, TeamCheckAction::NeedsYou)
    );
    let other = Ran {
        output: "another error".to_owned(),
        ..same.clone()
    };
    assert_eq!(
        super::decide(&other, std::slice::from_ref(&earlier), 3),
        (1, TeamCheckAction::SentBack)
    );
    let many: Vec<cm_proto::TeamCheck> = (0..5).map(|_| earlier.clone()).collect();
    assert_eq!(
        super::decide(&other, &many, 3),
        (1, TeamCheckAction::NeedsYou),
        "twice the rounds in all"
    );
    let passed = Ran {
        outcome: TeamCheckOutcome::Passed,
        exit_code: Some(0),
        output: String::new(),
    };
    assert_eq!(
        super::decide(&passed, &many, 3),
        (0, TeamCheckAction::Review)
    );
}

/// Task `job` becomes a task of the tests' team, naming `named` checks, whose project lists
/// `defs`.
async fn team_task(fixture: &Fixture, job: &str, named: &[&str], defs: &[cm_proto::TeamCheckDef]) {
    use crate::team::roles::pack::tests::{TEAM, place, role_team};
    let mut team = role_team();
    team.factory_running = true;
    team.folders = vec![fixture.repo.display().to_string()];
    // Lucky codes: a task sent back goes on with it.
    team.roles[1].members = vec![cm_proto::TeamMember {
        worker: cm_proto::TeamMemberRef::Account(fixture.helper),
        name: "Lucky".into(),
        concurrency: 2,
        running: 0,
        model: None,
        effort: None,
    }];
    fixture.team.put_role_team(team).await;
    let folder = fixture.repo.display().to_string();
    let records: Vec<cm_store::TeamCheckDefRecord> = defs
        .iter()
        .map(crate::teams::checks::stored_check_def)
        .collect();
    {
        let folder = folder.clone();
        fixture
            .store
            .call(move |store| store.set_team_check_defs(TEAM, &folder, &records))
            .await
            .unwrap();
    }
    let named: Vec<String> = named.iter().map(|id| (*id).to_owned()).collect();
    fixture
        .team
        .change(job, true, |entry| {
            let mut place = place(Some("coding"));
            place.work = Some(cm_proto::TeamWork {
                checks: named,
                ..cm_proto::TeamWork::default()
            });
            entry.job.place = Some(place);
            entry.job.folder = folder;
        })
        .await;
}

fn def(
    id: &str,
    command: &str,
    platform: Option<cm_proto::WorkPlatform>,
    when: &[cm_proto::TeamCheckWhen],
) -> cm_proto::TeamCheckDef {
    cm_proto::TeamCheckDef {
        id: id.into(),
        name: None,
        command: command.into(),
        timeout_minutes: 1,
        platform,
        when: when.to_vec(),
    }
}

#[tokio::test]
async fn a_team_task_runs_its_projects_task_checks_in_order_where_each_belongs() {
    use cm_proto::TeamCheckWhen::{Final, Task};
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    team_task(
        &fixture,
        &job,
        &[],
        &[
            def("lint", "just lint", None, &[Task]),
            def("e2e", "just e2e", None, &[Final]),
            def(
                "mac",
                "echo on-this-mac",
                Some(cm_proto::WorkPlatform::Mac),
                &[Task],
            ),
            def(
                "win",
                "echo on-windows",
                Some(cm_proto::WorkPlatform::Windows),
                &[Task],
            ),
        ],
    )
    .await;
    reports(&claude, "## What I did\nFixed it").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(
        ran_checks(&fixture)
            .into_iter()
            .map(|(argv, _)| argv[2].clone())
            .collect::<Vec<_>>(),
        ["just lint"],
        "only the task check without a platform runs in Lucky's Linux"
    );
    let checks = checks(&fixture.team, &job).await;
    let ran: Vec<(Option<&str>, TeamCheckOutcome)> = checks
        .iter()
        .map(|check| (check.id.as_deref(), check.outcome))
        .collect();
    if cfg!(target_os = "macos") {
        assert_eq!(
            ran,
            [
                (Some("lint"), TeamCheckOutcome::Passed),
                (Some("mac"), TeamCheckOutcome::Passed),
                (Some("win"), TeamCheckOutcome::DidNotRun),
            ]
        );
        assert!(checks[1].output.contains("on-this-mac"), "on this computer");
        assert_eq!(checks[2].output, "this computer is not a Windows PC");
    }
    let notifications = fixture.team.notifications().await;
    let told = &notifications[0].text;
    assert!(
        told.starts_with("Its checks lint (`just lint`), mac (`echo on-this-mac`) passed."),
        "{told}"
    );
    assert!(
        told.contains("Its check win (`echo on-windows`) did not run"),
        "{told}"
    );
}

#[tokio::test]
async fn a_task_runs_the_checks_it_names_and_stops_at_the_first_failure() {
    use cm_proto::TeamCheckWhen::{Merge, Task};
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    team_task(
        &fixture,
        &job,
        &["gone", "unit", "lint"],
        &[
            def("lint", "just lint", None, &[Task]),
            def("unit", "just unit", None, &[Merge]),
        ],
    )
    .await;
    fixture
        .linux
        .checks
        .lock()
        .unwrap()
        .push_back((1, "unit: 1 failed".to_owned()));
    reports(&claude, "## What I did\nFixed it").await;
    let mut again =
        tokio::time::timeout(std::time::Duration::from_secs(20), fixture.claudes.recv())
            .await
            .expect("the task goes back to Lucky")
            .unwrap();
    let feedback = again.read_input().await;
    assert!(feedback.contains("the project's check unit"), "{feedback}");
    assert!(feedback.contains("$ just unit"), "{feedback}");
    let checks = checks(&fixture.team, &job).await;
    let ran: Vec<(Option<&str>, TeamCheckOutcome, TeamCheckAction)> = checks
        .iter()
        .map(|check| (check.id.as_deref(), check.outcome, check.action))
        .collect();
    assert_eq!(
        ran,
        [
            (
                Some("gone"),
                TeamCheckOutcome::DidNotRun,
                TeamCheckAction::Review
            ),
            (
                Some("unit"),
                TeamCheckOutcome::Failed,
                TeamCheckAction::SentBack
            ),
        ],
        "lint never ran"
    );
    assert_eq!(
        checks[0].output,
        "the check gone is no longer in the project's list"
    );
    assert_eq!(checks[1].streak, 1);
}

#[test]
fn failures_count_per_check() {
    use cm_proto::TeamCheck;
    let check = |id: Option<&str>, outcome| {
        TeamHistoryEntry::Check(TeamCheck {
            id: id.map(str::to_owned),
            command: "t".to_owned(),
            outcome,
            exit_code: Some(1),
            output: String::new(),
            streak: 1,
            action: TeamCheckAction::SentBack,
            started_at: jiff::Timestamp::UNIX_EPOCH,
            ended_at: jiff::Timestamp::UNIX_EPOCH,
        })
    };
    let entries = vec![
        check(None, TeamCheckOutcome::Failed),
        check(Some("unit"), TeamCheckOutcome::Failed),
        check(Some("lint"), TeamCheckOutcome::Passed),
        check(Some("unit"), TeamCheckOutcome::Failed),
    ];
    assert_eq!(
        super::failures_since_review(&entries, Some("unit")).len(),
        2
    );
    assert_eq!(
        super::failures_since_review(&entries, Some("lint")).len(),
        0
    );
    assert_eq!(
        super::failures_since_review(&entries, Some("default")).len(),
        1,
        "checks from before lists are the project's default"
    );
}

/// A check failing the same way `checkRounds` times is a rejection: once that makes two, the
/// task goes to another member of its role instead of waking the main account
/// (`docs/team-dispatch.md`〈逐級升級〉).
#[tokio::test]
async fn needing_the_lead_a_second_time_hands_the_task_to_another_member() {
    use crate::team::roles::pack::tests::TEAM;
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    team_task(
        &fixture,
        &job,
        &[],
        &[def(
            "unit",
            "just unit",
            None,
            &[cm_proto::TeamCheckWhen::Task],
        )],
    )
    .await;
    let mut team = fixture.team.role_team(TEAM).await.unwrap();
    team.roles[1].members.push(cm_proto::TeamMember {
        worker: cm_proto::TeamMemberRef::Account(fixture.other),
        name: "Other".into(),
        concurrency: 1,
        running: 0,
        model: None,
        effort: None,
    });
    team.factory_running = false;
    fixture.team.put_role_team(team).await;
    fixture
        .store
        .call(|store| {
            store.set_teams_review_policy(
                TEAM,
                &TeamReviewPolicyRecord {
                    check_rounds: 1,
                    ..TeamReviewPolicyRecord::default()
                },
            )
        })
        .await
        .unwrap();
    fixture
        .team
        .change(&job, true, |entry| {
            entry.job.place.as_mut().unwrap().flow.escalation = Some(cm_proto::TeamEscalation {
                level: 1,
                rejections: 1,
                from: None,
                at: jiff::Timestamp::UNIX_EPOCH,
            });
        })
        .await;
    fixture
        .linux
        .checks
        .lock()
        .unwrap()
        .push_back((1, "unit: 1 failed".to_owned()));
    reports(&claude, "## What I did\nFixed it").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::ChangesRequested)
        .await;
    let task = fixture.team.job(&job).unwrap();
    let escalation = task.place.unwrap().flow.escalation.unwrap();
    assert_eq!((escalation.level, escalation.rejections), (2, 0));
    assert_eq!(
        escalation.from.unwrap().worker,
        cm_proto::TeamMemberRef::Account(fixture.helper)
    );
    let avoid = fixture
        .team
        .board()
        .get(&job)
        .map(|entry| (entry.avoid.clone(), entry.avoid_cause));
    assert_eq!(
        avoid,
        Some((
            Some(crate::team::scheduler::plan::WorkerKey::Account(
                fixture.helper
            )),
            Some(cm_proto::TeamHandoverCause::Escalated)
        ))
    );
    assert!(
        fixture.team.notifications().await.is_empty(),
        "the main account is not woken"
    );
    let pending = fixture
        .team
        .board()
        .get(&job)
        .unwrap()
        .pending
        .clone()
        .unwrap();
    assert!(
        pending.contains("another member takes the task over"),
        "{pending}"
    );
}
