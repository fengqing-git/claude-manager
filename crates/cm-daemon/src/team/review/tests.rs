//! Cross review and escalation on a team module with tasks put straight on its board: the
//! review task handed out, verdicts by tool and by the report's last line, rounds, and the
//! escalation levels. The team's factory is off, so nothing starts by itself: each test plays
//! the runs' ends.
#![cfg(unix)]

use cm_proto::{
    CrossReview, TeamCheckDef, TeamCheckWhen, TeamCrossReviewOutcome, TeamFallbackStep,
    TeamHandoverCause, TeamHistoryEntry, TeamJobState, TeamMember, TeamMemberRef, TeamNoteKind,
    TeamNotificationKind, TeamReviewVerdict, TeamRisk, TeamRolePreset, TeamSpeaker, TeamWork,
    WorkKind,
};
use serde_json::json;

use super::Route;
use crate::team::git::Outcome;
use crate::team::roles::pack::tests::{TEAM, file, role_task, role_team};
use crate::team::tests::{Fixture, fixture};

/// The tests' team: Main leads, Lucky codes, Other reviews; its factory is off.
async fn bench(coders: &[&str]) -> Fixture {
    let fixture = fixture().await;
    let mut team = role_team();
    team.factory_running = false;
    team.folders = vec![fixture.repo.display().to_string()];
    let member = |account, name: &str| TeamMember {
        worker: TeamMemberRef::Account(account),
        name: name.into(),
        concurrency: 1,
        running: 0,
        model: None,
        effort: None,
    };
    let review = TeamRolePreset::CodeReview;
    team.roles.push(cm_proto::TeamRole {
        id: review.id().into(),
        preset: Some(review),
        name: None,
        duty: None,
        avatar: review.default_avatar(),
        model: None,
        effort: None,
        rules: cm_proto::TeamRoleRules::default(),
        kinds: review.default_kinds().to_vec(),
        has_own_kinds: false,
        members: vec![member(fixture.other, "Other")],
    });
    for role in &mut team.roles {
        match role.id.as_str() {
            cm_proto::LEAD_ROLE => role.members = vec![member(fixture.main, "Main")],
            "coding" => {
                role.members = coders
                    .iter()
                    .map(|name| match *name {
                        "Lucky" => member(fixture.helper, "Lucky"),
                        _ => member(fixture.other, "Other"),
                    })
                    .collect();
            }
            _ => {}
        }
    }
    fixture.team.put_role_team(team).await;
    fixture
}

/// Task `id` of `coding` reported on Lucky: medium risk, two files changed, waiting in review.
async fn reported(fixture: &Fixture, id: &str) {
    // `role_task` puts the plain team back: the bench's goes back over it.
    let team = fixture.team.role_team(TEAM).await.unwrap();
    role_task(fixture, id).await;
    fixture.team.put_role_team(team).await;
    fixture
        .team
        .change(id, true, |entry| {
            entry.job.state = TeamJobState::Review;
            entry.job.risk = TeamRisk::Medium;
            entry.job.folder = fixture.repo.display().to_string();
            entry.job.changed_files = Some(2);
            entry.outcome = Some(Outcome {
                diff_stat: String::new(),
                commits: vec!["abc1234 Fix login".into()],
                uncommitted: Vec::new(),
                changed_files: Some(2),
                files: vec![file("src/login.rs"), file("src/form.rs")],
            });
        })
        .await;
}

/// The review task of `target`'s current round.
fn review_of(fixture: &Fixture, target: &str) -> String {
    fixture
        .team
        .job(target)
        .and_then(|job| job.place?.flow.review?.job)
        .expect("an open review")
}

/// Review task `id` ran on Other and reported `report`.
async fn review_reports(fixture: &Fixture, id: &str, report: &str) {
    let other = fixture.other;
    fixture
        .team
        .change(id, true, |entry| {
            entry.job.state = TeamJobState::Review;
            entry.job.helper = Some(other);
            entry.job.helper_name = "Other".into();
            entry.job.worktree = format!("/repo/.claude/worktrees/cm-other-{}", entry.job.id);
        })
        .await;
    fixture
        .team
        .after_report(id, TeamJobState::Review, Route::Verdict, Some(report), "")
        .await;
}

/// The original task reported again after changes.
async fn reports_again(fixture: &Fixture, id: &str) {
    let helper = fixture.helper;
    fixture
        .team
        .change(id, true, |entry| {
            entry.job.state = TeamJobState::Review;
            entry.job.helper = Some(helper);
            entry.pending = None;
        })
        .await;
}

async fn finished(fixture: &Fixture, job: &str) -> Vec<String> {
    fixture
        .team
        .notifications()
        .await
        .into_iter()
        .filter(|note| note.job == job && note.kind == TeamNotificationKind::Finished)
        .map(|note| note.text)
        .collect()
}

async fn cross_reviews(fixture: &Fixture, job: &str) -> Vec<cm_proto::TeamCrossReview> {
    fixture
        .team
        .history_entries(job)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|entry| match entry {
            TeamHistoryEntry::CrossReview(review) => Some(review),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_risky_report_goes_to_a_review_task_pinned_to_the_reviewer() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(2)).await,
        Route::CrossReview
    );
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(0)).await,
        Route::Tell,
        "nothing changed: nothing to review"
    );
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    let job = fixture.team.job(&review).unwrap();
    assert_eq!(job.title, "Review \"Fix login\"");
    assert_eq!(job.risk, TeamRisk::Low);
    let place = job.place.clone().unwrap();
    assert_eq!(place.role.as_deref(), Some("code_review"));
    let work = place.work.unwrap();
    assert_eq!(work.kind, Some(WorkKind::Review));
    assert_eq!(work.size, Some(cm_proto::TaskSize::Small), "8 lines");
    assert!(work.areas.is_empty());
    let placement = place.placement.unwrap();
    assert_eq!(placement.step, TeamFallbackStep::Named);
    assert!(placement.is_pinned);
    assert_eq!(
        placement.worker.unwrap().worker,
        TeamMemberRef::Account(fixture.other)
    );
    let reviews = place.flow.reviews.unwrap();
    assert_eq!((reviews.job.as_str(), reviews.round), ("t0001", 1));
    assert_eq!(
        job.base.as_deref(),
        Some("abc1234"),
        "from the author's commit"
    );
    let link = fixture
        .team
        .job("t0001")
        .unwrap()
        .place
        .unwrap()
        .flow
        .review
        .unwrap();
    assert_eq!(link.round, 1);
    assert!(link.same_engine, "every member runs Claude");
    assert_eq!(link.reviewer.name, "Other");
    assert!(finished(&fixture, "t0001").await.is_empty(), "監工 waits");
    assert_eq!(
        fixture.team.route_report(&review, true, Some(0)).await,
        Route::Verdict
    );
    // Claude Manager created it.
    let created = fixture.team.history_entries(&review).await.unwrap();
    assert!(matches!(&created[0], TeamHistoryEntry::Created(created)
        if created.by == TeamSpeaker::Check));
}

#[tokio::test]
async fn the_policy_decides_and_review_work_is_never_reviewed() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    fixture
        .team
        .change("t0001", true, |entry| entry.job.risk = TeamRisk::Normal)
        .await;
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(2)).await,
        Route::Tell,
        "normal counts as low"
    );
    let mut team = fixture.team.role_team(TEAM).await.unwrap();
    team.dispatch.cross_review = CrossReview::All;
    fixture.team.put_role_team(team.clone()).await;
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(2)).await,
        Route::CrossReview
    );
    fixture
        .team
        .change("t0001", true, |entry| {
            entry.job.place.as_mut().unwrap().work = Some(TeamWork {
                kind: Some(WorkKind::Acceptance),
                ..TeamWork::default()
            });
        })
        .await;
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(2)).await,
        Route::Tell
    );
    team.dispatch.cross_review = CrossReview::Off;
    fixture.team.put_role_team(team).await;
    fixture
        .team
        .change("t0001", true, |entry| {
            entry.job.place.as_mut().unwrap().work = None;
            entry.job.risk = TeamRisk::High;
        })
        .await;
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(2)).await,
        Route::Tell
    );
}

#[tokio::test]
async fn a_pass_tells_the_lead_with_the_reviewers_words() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    review_reports(
        &fixture,
        &review,
        "Looked at both files.\n- Consider a test for the empty form\nVERDICT: PASS",
    )
    .await;
    assert_eq!(fixture.team.job(&review).unwrap().state, TeamJobState::Done);
    let job = fixture.team.job("t0001").unwrap();
    assert_eq!(job.state, TeamJobState::Review, "監工 decides");
    let link = job.place.unwrap().flow.review.unwrap();
    assert_eq!(link.verdict, Some(TeamReviewVerdict::Pass));
    assert_eq!(link.job, None);
    let told = finished(&fixture, "t0001").await;
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("Cross review by Other (claude): passed."),
        "{}",
        told[0]
    );
    assert!(told[0].contains("- Consider a test for the empty form"));
    assert!(told[0].contains("<review-data-"), "member words as data");
    let rounds = cross_reviews(&fixture, "t0001").await;
    assert_eq!(rounds.len(), 1);
    assert_eq!(rounds[0].outcome, TeamCrossReviewOutcome::Pass);
    assert_eq!(rounds[0].job.as_deref(), Some(review.as_str()));
    assert_eq!(rounds[0].reviewer.as_ref().unwrap().name, "Other");
}

#[tokio::test]
async fn the_tools_verdict_wins_over_the_reports_last_line() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    let input = |value| serde_json::from_value(value).unwrap();
    let error = fixture
        .team
        .give_verdict("t0001", input(json!({"verdict": "pass"})))
        .await
        .unwrap_err();
    assert!(error.contains("only a review task"), "{error}");
    fixture
        .team
        .give_verdict(&review, input(json!({"verdict": "pass"})))
        .await
        .unwrap();
    fixture
        .team
        .give_verdict(
            &review,
            input(json!({"verdict": "changes", "summary": "One gap",
                "findings": [{"text": "Handle the empty form", "file": "src/form.rs", "line": 9}]})),
        )
        .await
        .unwrap();
    review_reports(&fixture, &review, "All fine.\nVERDICT: PASS").await;
    let job = fixture.team.job("t0001").unwrap();
    assert_eq!(
        job.state,
        TeamJobState::ChangesRequested,
        "the tool's changes"
    );
    assert_eq!(job.round, 1);
    let history = fixture.team.history_entries("t0001").await.unwrap();
    let sent = history
        .iter()
        .find_map(|entry| match entry {
            TeamHistoryEntry::Review(review) if review.by == TeamSpeaker::Reviewer => {
                Some(review.clone())
            }
            _ => None,
        })
        .expect("sent back by the reviewer");
    assert!(
        sent.text
            .starts_with("[Changes requested by a cross review - round 1]")
    );
    assert!(
        sent.text
            .contains("- Handle the empty form (src/form.rs:9)")
    );
    let escalation = job.place.unwrap().flow.escalation.unwrap();
    assert_eq!(
        (escalation.level, escalation.rejections),
        (1, 1),
        "one rejection"
    );
    assert!(
        finished(&fixture, "t0001").await.is_empty(),
        "監工 is not woken"
    );
}

#[tokio::test]
async fn three_rounds_of_changes_then_the_lead_decides() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    for round in 1..=3_u32 {
        assert!(
            fixture.team.start_cross_review("t0001").await,
            "round {round}"
        );
        let review = review_of(&fixture, "t0001");
        let target = fixture
            .team
            .job(&review)
            .unwrap()
            .place
            .unwrap()
            .flow
            .reviews
            .unwrap();
        assert_eq!(target.round, round);
        if round > 1 {
            let text = fixture
                .team
                .board()
                .get(&review)
                .unwrap()
                .order
                .spec
                .clone()
                .unwrap();
            assert!(text.contains("What the last round found"), "{text}");
            assert!(text.contains("The last round looked at"), "{text}");
        }
        review_reports(
            &fixture,
            &review,
            &format!("- Still broken {round}\nVERDICT: CHANGES"),
        )
        .await;
        let job = fixture.team.job("t0001").unwrap();
        let escalation = job.place.as_ref().unwrap().flow.escalation.clone().unwrap();
        match round {
            1 => {
                assert_eq!(job.state, TeamJobState::ChangesRequested);
                assert_eq!((escalation.level, escalation.rejections), (1, 1));
            }
            2 => {
                // Two rejections: level 2, but nobody else in the role can do it.
                assert_eq!(job.state, TeamJobState::ChangesRequested);
                assert_eq!((escalation.level, escalation.rejections), (2, 0));
            }
            _ => {
                assert_eq!(job.state, TeamJobState::Review, "not sent back again");
                assert_eq!((escalation.level, escalation.rejections), (2, 1));
            }
        }
        if round < 3 {
            reports_again(&fixture, "t0001").await;
        }
    }
    let told = finished(&fixture, "t0001").await;
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("Cross review asked for changes 3 times; the last findings"),
        "{}",
        told[0]
    );
    assert!(told[0].contains("Still broken 3"));
    // A new report after the lead sent it back starts a new review.
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    let round = fixture
        .team
        .job(&review)
        .unwrap()
        .place
        .unwrap()
        .flow
        .reviews
        .unwrap()
        .round;
    assert_eq!(round, 1);
}

#[tokio::test]
async fn no_verdict_is_asked_for_once_then_the_lead_reviews_it() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    review_reports(&fixture, &review, "I looked around.").await;
    let job = fixture.team.job(&review).unwrap();
    assert_eq!(
        job.state,
        TeamJobState::ChangesRequested,
        "asked for its verdict"
    );
    let pending = fixture
        .team
        .board()
        .get(&review)
        .unwrap()
        .pending
        .clone()
        .unwrap();
    assert!(pending.contains("Your review gave no verdict"), "{pending}");
    assert!(finished(&fixture, "t0001").await.is_empty());
    review_reports(&fixture, &review, "Still looking.").await;
    assert_eq!(fixture.team.job(&review).unwrap().state, TeamJobState::Done);
    let told = finished(&fixture, "t0001").await;
    assert_eq!(told.len(), 1);
    assert!(
        told[0].starts_with("Cross review gave no verdict."),
        "{}",
        told[0]
    );
    let rounds = cross_reviews(&fixture, "t0001").await;
    assert_eq!(
        rounds.last().unwrap().outcome,
        TeamCrossReviewOutcome::NoVerdict
    );
    assert_eq!(
        fixture
            .team
            .job("t0001")
            .unwrap()
            .place
            .unwrap()
            .flow
            .escalation,
        None,
        "a review task's own send-back counts for nothing"
    );
}

#[tokio::test]
async fn a_cancelled_review_lets_the_lead_review_it() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    fixture
        .team
        .cancel(&review, TeamSpeaker::User)
        .await
        .unwrap();
    let cancelled_news = async |job: &str| {
        fixture
            .team
            .notifications()
            .await
            .into_iter()
            .filter(|note| note.job == job && note.kind == TeamNotificationKind::Cancelled)
            .count()
    };
    assert_eq!(cancelled_news(&review).await, 1, "the person cancelled it");
    let told = finished(&fixture, "t0001").await;
    assert_eq!(told.len(), 1, "{told:?}");
    let rounds = cross_reviews(&fixture, "t0001").await;
    assert_eq!(
        rounds.last().unwrap().outcome,
        TeamCrossReviewOutcome::NoVerdict
    );
    // The lead accepting a task whose review is open stops that review.
    assert!(fixture.team.start_cross_review("t0001").await);
    let review = review_of(&fixture, "t0001");
    fixture
        .team
        .accept("t0001", None, TeamSpeaker::Leader)
        .await
        .unwrap();
    assert_eq!(
        fixture.team.job(&review).unwrap().state,
        TeamJobState::Cancelled
    );
    assert_eq!(
        cancelled_news(&review).await,
        0,
        "stopped by Claude Manager itself: no news"
    );
    // Nor when it was running and its run's end tells how it ended.
    fixture
        .team
        .notify_end(&review, TeamJobState::Cancelled, None, None)
        .await;
    assert_eq!(cancelled_news(&review).await, 0, "nor at its run's end");
    assert_eq!(
        fixture
            .team
            .job("t0001")
            .unwrap()
            .place
            .unwrap()
            .flow
            .review
            .unwrap()
            .job,
        None
    );
}

#[tokio::test]
async fn nobody_to_review_skips_it() {
    let fixture = bench(&["Lucky"]).await;
    let mut team = fixture.team.role_team(TEAM).await.unwrap();
    team.roles.retain(|role| role.id != "code_review");
    fixture.team.put_role_team(team).await;
    reported(&fixture, "t0001").await;
    assert!(!fixture.team.start_cross_review("t0001").await);
    let rounds = cross_reviews(&fixture, "t0001").await;
    assert_eq!(rounds.len(), 1);
    assert_eq!(rounds[0].outcome, TeamCrossReviewOutcome::Skipped);
    // Told as before by whoever routed it.
    fixture
        .team
        .after_report(
            "t0001",
            TeamJobState::Review,
            Route::CrossReview,
            None,
            "Its report",
        )
        .await;
    assert_eq!(finished(&fixture, "t0001").await, ["Its report"]);
}

#[tokio::test]
async fn an_integration_task_goes_to_part_a2_and_without_it_to_the_lead() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    fixture
        .team
        .change("t0001", true, |entry| {
            entry.job.place.as_mut().unwrap().flow.integrates = Some(cm_proto::TeamIntegrates {
                job: "t0999".into(),
                commit: "a".repeat(40),
                cause: cm_proto::TeamIntegrateCause::Conflict,
                round: 1,
            });
        })
        .await;
    assert_eq!(
        fixture.team.route_report("t0001", true, Some(2)).await,
        Route::Integration,
        "never cross-reviewed"
    );
    assert_eq!(
        fixture.team.route_report("t0001", false, Some(2)).await,
        Route::Tell,
        "a check that did not pass goes to 監工"
    );
    fixture
        .team
        .after_report(
            "t0001",
            TeamJobState::Review,
            Route::Integration,
            None,
            "Merged",
        )
        .await;
    // Part A2's shell takes nothing over yet: 監工 hears of it as before.
    assert_eq!(finished(&fixture, "t0001").await, ["Merged"]);
    assert!(super::integrations_reported().contains(&"t0001".to_owned()));
}

#[tokio::test]
async fn sent_back_twice_goes_to_another_member_then_fails_and_starts_over_on_retry() {
    let fixture = bench(&["Lucky", "Other"]).await;
    reported(&fixture, "t0001").await;
    let send_back = async |by| {
        fixture
            .team
            .send_back("t0001", "Not yet".into(), by)
            .await
            .unwrap()
    };
    let level = |job: &cm_proto::TeamJob| {
        let escalation = job.place.as_ref().unwrap().flow.escalation.clone().unwrap();
        (escalation.level, escalation.rejections)
    };
    let job = send_back(TeamSpeaker::Leader).await;
    assert_eq!(level(&job), (1, 1));
    reports_again(&fixture, "t0001").await;
    let job = send_back(TeamSpeaker::User).await;
    assert_eq!(level(&job), (2, 0));
    let entry_avoid = fixture
        .team
        .board()
        .get("t0001")
        .map(|entry| (entry.avoid.clone(), entry.avoid_cause));
    assert_eq!(
        entry_avoid,
        Some((
            Some(crate::team::scheduler::plan::WorkerKey::Account(
                fixture.helper
            )),
            Some(TeamHandoverCause::Escalated)
        )),
        "Lucky is left for Other"
    );
    let history = fixture.team.history_entries("t0001").await.unwrap();
    assert!(history.iter().any(|entry| matches!(entry,
        TeamHistoryEntry::Escalated(escalated) if escalated.level == 2 && escalated.from.name == "Lucky")));
    // Other takes it, and is sent back twice too.
    let other = fixture.other;
    for by in [TeamSpeaker::Leader, TeamSpeaker::Leader] {
        fixture
            .team
            .change("t0001", true, |entry| {
                entry.job.state = TeamJobState::Review;
                entry.job.helper = Some(other);
                entry.job.helper_name = "Other".into();
                entry.avoid = None;
                entry.avoid_cause = None;
            })
            .await;
        send_back(by).await;
    }
    let job = fixture.team.job("t0001").unwrap();
    assert_eq!(job.state, TeamJobState::Failed);
    assert_eq!(job.note_kind, Some(TeamNoteKind::Escalated));
    assert_eq!(level(&job), (3, 2));
    let failed: Vec<String> = fixture
        .team
        .notifications()
        .await
        .into_iter()
        .filter(|note| note.kind == TeamNotificationKind::Failed)
        .map(|note| note.text)
        .collect();
    assert_eq!(failed, [crate::team::escalation::failed_text(2)]);
    let note = fixture.team.job("t0001").unwrap().note.unwrap();
    assert!(
        note.starts_with("2 members could not get it accepted"),
        "{note}"
    );
    fixture.team.retry("t0001").await.unwrap();
    assert_eq!(
        fixture
            .team
            .job("t0001")
            .unwrap()
            .place
            .unwrap()
            .flow
            .escalation,
        None,
        "a retry starts over at level 1"
    );
}

#[tokio::test]
async fn a_roles_only_member_sent_back_four_times_fails_as_the_only_one() {
    let fixture = bench(&["Lucky"]).await;
    reported(&fixture, "t0001").await;
    for round in 1..=4 {
        if round > 1 {
            reports_again(&fixture, "t0001").await;
        }
        fixture
            .team
            .send_back("t0001", "Not yet".into(), TeamSpeaker::Leader)
            .await
            .unwrap();
    }
    let job = fixture.team.job("t0001").unwrap();
    assert_eq!(job.state, TeamJobState::Failed);
    let escalation = job.place.unwrap().flow.escalation.unwrap();
    assert_eq!(escalation.level, 3);
    assert_eq!(escalation.from, None, "level 2 kept Lucky");
    let failed: Vec<String> = fixture
        .team
        .notifications()
        .await
        .into_iter()
        .filter(|note| note.kind == TeamNotificationKind::Failed)
        .map(|note| note.text)
        .collect();
    assert_eq!(failed, [crate::team::escalation::failed_text(1)]);
    assert!(failed[0].starts_with("Its only member could not get it accepted"));
    assert!(!failed[0].contains("Two members"));
    let note = job.note.unwrap();
    assert!(
        note.starts_with("Its only member could not get it accepted"),
        "{note}"
    );
}

#[tokio::test]
async fn checks_and_ordinary_check_send_backs_do_not_count_and_acceptance_clears() {
    let fixture = bench(&["Lucky", "Other"]).await;
    reported(&fixture, "t0001").await;
    let job = fixture
        .team
        .send_back("t0001", "The check failed".into(), TeamSpeaker::Check)
        .await
        .unwrap();
    assert_eq!(job.place.unwrap().flow.escalation, None);
    reports_again(&fixture, "t0001").await;
    fixture
        .team
        .send_back("t0001", "Fix it".into(), TeamSpeaker::Leader)
        .await
        .unwrap();
    reports_again(&fixture, "t0001").await;
    // The person hands it to a member by hand: the count starts over at its level.
    fixture.team.reset_rejections("t0001").await;
    let escalation = fixture
        .team
        .job("t0001")
        .unwrap()
        .place
        .unwrap()
        .flow
        .escalation
        .unwrap();
    assert_eq!((escalation.level, escalation.rejections), (1, 0));
    fixture
        .team
        .accept("t0001", None, TeamSpeaker::Leader)
        .await
        .unwrap();
    assert_eq!(
        fixture
            .team
            .job("t0001")
            .unwrap()
            .place
            .unwrap()
            .flow
            .escalation,
        None
    );
    assert!(
        crate::team::orders::review::merges_asked().contains(&"t0001".to_owned()),
        "accepting it asks for its merge"
    );
}

#[tokio::test]
async fn a_check_the_site_cannot_run_does_not_stop_the_rest() {
    use crate::team::checks::sites::CheckSite;
    let fixture = bench(&["Lucky"]).await;
    let folder = fixture.repo.display().to_string();
    // A platform this computer is not: Windows on a Mac.
    let foreign = if cfg!(windows) {
        cm_proto::WorkPlatform::Mac
    } else {
        cm_proto::WorkPlatform::Windows
    };
    let def = |id: &str, platform| TeamCheckDef {
        id: id.into(),
        name: None,
        command: format!("just {id}"),
        timeout_minutes: 1,
        platform,
        when: vec![TeamCheckWhen::Merge],
    };
    let records: Vec<cm_store::TeamCheckDefRecord> =
        [def("elsewhere", Some(foreign)), def("lint", None)]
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
    let site = CheckSite {
        team: TEAM.into(),
        folder,
        worktree: fixture.repo.clone(),
        account: fixture.main,
        origin: "team:goal:oaaaaa".into(),
        commit: crate::team::testing::COMMIT.into(),
    };
    fixture
        .linux
        .checks
        .lock()
        .unwrap()
        .push_back((0, "lint ok".to_owned()));
    let stop = tokio_util::sync::CancellationToken::new();
    let results = fixture
        .team
        .run_site_checks(&site, TeamCheckWhen::Merge, &stop)
        .await;
    let ran: Vec<(&str, cm_proto::TeamCheckOutcome)> = results
        .iter()
        .map(|result| (result.id.as_str(), result.outcome))
        .collect();
    assert_eq!(
        ran,
        [
            ("elsewhere", cm_proto::TeamCheckOutcome::DidNotRun),
            ("lint", cm_proto::TeamCheckOutcome::Passed),
        ],
        "the next check still runs"
    );
    assert!(
        results[0].output.starts_with("this computer is not"),
        "{}",
        results[0].output
    );
    let linux_runs = fixture
        .linux
        .programs
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, argv, _)| argv.get(1).is_some_and(|flag| flag == "-lc"))
        .count();
    assert_eq!(
        linux_runs, 1,
        "only lint ran: nothing ran for the other platform"
    );
}

#[tokio::test]
async fn site_checks_run_in_order_where_their_platform_says_and_stop_at_a_failure() {
    use crate::team::checks::sites::CheckSite;
    let fixture = bench(&["Lucky"]).await;
    let folder = fixture.repo.display().to_string();
    let def = |id: &str, command: &str, platform, when: &[TeamCheckWhen]| TeamCheckDef {
        id: id.into(),
        name: None,
        command: command.into(),
        timeout_minutes: 1,
        platform,
        when: when.to_vec(),
    };
    let defs = [
        def(
            "lint",
            "just lint",
            None,
            &[TeamCheckWhen::Task, TeamCheckWhen::Merge],
        ),
        def(
            "here",
            "echo on-this-computer",
            Some(cm_proto::WorkPlatform::Mac),
            &[TeamCheckWhen::Merge],
        ),
        def(
            "unit",
            "just unit",
            Some(cm_proto::WorkPlatform::Linux),
            &[TeamCheckWhen::Merge],
        ),
        def("e2e", "just e2e", None, &[TeamCheckWhen::Task]),
    ];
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
    let site = CheckSite {
        team: TEAM.into(),
        folder,
        worktree: fixture.repo.clone(),
        account: fixture.main,
        origin: "team:goal:oaaaaa".into(),
        commit: crate::team::testing::COMMIT.into(),
    };
    let stop = tokio_util::sync::CancellationToken::new();
    fixture
        .linux
        .checks
        .lock()
        .unwrap()
        .extend([(0, "lint ok".to_owned()), (1, "unit failed".to_owned())]);
    let results = fixture
        .team
        .run_site_checks(&site, TeamCheckWhen::Merge, &stop)
        .await;
    let ids: Vec<&str> = results.iter().map(|result| result.id.as_str()).collect();
    if cfg!(target_os = "macos") {
        assert_eq!(ids, ["lint", "here", "unit"], "stops at the failure");
        assert_eq!(results[1].outcome, cm_proto::TeamCheckOutcome::Passed);
        assert!(results[1].output.contains("on-this-computer"));
        assert_eq!(results[2].outcome, cm_proto::TeamCheckOutcome::Failed);
    }
    assert_eq!(results[0].outcome, cm_proto::TeamCheckOutcome::Passed);
    // Final checks: none marked final, so those marked task.
    fixture
        .linux
        .checks
        .lock()
        .unwrap()
        .extend([(0, String::new()), (0, String::new())]);
    let results = fixture
        .team
        .run_site_checks(&site, TeamCheckWhen::Final, &stop)
        .await;
    let ids: Vec<&str> = results.iter().map(|result| result.id.as_str()).collect();
    assert_eq!(ids, ["lint", "e2e"]);
    stop.cancel();
    assert!(
        fixture
            .team
            .run_site_checks(&site, TeamCheckWhen::Final, &stop)
            .await
            .is_empty(),
        "stopped: nothing runs"
    );
}
