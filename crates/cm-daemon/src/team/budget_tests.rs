//! A team's day of task runs and its goals' tasks (`docs/team-dispatch.md`〈預算〉).

use jiff::Timestamp;
use jiff::tz::TimeZone;
use pretty_assertions::assert_eq;

use super::*;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

#[test]
fn a_day_runs_from_local_midnight_to_the_next() {
    let taipei = TimeZone::get("Asia/Taipei").unwrap();
    // 23:30 on the 28th in Taipei.
    assert_eq!(
        local_day(at("2026-11-28T15:30:00Z"), &taipei),
        (at("2026-11-27T16:00:00Z"), at("2026-11-28T16:00:00Z"))
    );
    // The day the clocks went back in New York has 25 hours.
    let new_york = TimeZone::get("America/New_York").unwrap();
    assert_eq!(
        local_day(at("2026-11-01T12:00:00Z"), &new_york),
        (at("2026-11-01T04:00:00Z"), at("2026-11-02T05:00:00Z"))
    );
    // São Paulo skipped midnight on 2018-11-04: that day began at 01:00.
    let sao_paulo = TimeZone::get("America/Sao_Paulo").unwrap();
    assert_eq!(
        local_day(at("2018-11-04T14:00:00Z"), &sao_paulo),
        (at("2018-11-04T03:00:00Z"), at("2018-11-05T02:00:00Z"))
    );
}

#[test]
fn runs_count_from_midnight_to_now_each_for_itself() {
    let start = at("2026-11-28T00:00:00Z");
    let now = at("2026-11-28T10:00:00Z");
    let mut ledger = Ledger::default();
    // One that ends while the day is read counts with what the history says, once.
    ledger.ended(
        "g1",
        "t2",
        at("2026-11-28T03:00:00Z"),
        at("2026-11-28T04:30:00Z"),
    );
    assert!(!ledger.knows("g1", start));
    ledger.read(
        "g1",
        start,
        [
            // Began before midnight: only from midnight.
            (
                "t1".to_owned(),
                at("2026-11-27T23:00:00Z"),
                at("2026-11-28T01:00:00Z"),
            ),
            (
                "t2".to_owned(),
                at("2026-11-28T03:00:00Z"),
                at("2026-11-28T04:30:00Z"),
            ),
            // Ended before midnight: nothing.
            (
                "t0".to_owned(),
                at("2026-11-27T20:00:00Z"),
                at("2026-11-27T21:00:00Z"),
            ),
        ],
    );
    assert!(ledger.knows("g1", start));
    assert_eq!(ledger.used("g1", start, now, &[]), 9000);
    // Runs under way count until now, side by side: two for an hour are two hours.
    let running = [
        ("t3".to_owned(), at("2026-11-28T09:00:00Z")),
        ("t4".to_owned(), at("2026-11-28T09:00:00Z")),
    ];
    assert_eq!(ledger.used("g1", start, now, &running), 9000 + 7200);
    // One that ends is counted once, kept or still on the board.
    ledger.ended("g1", "t3", at("2026-11-28T09:00:00Z"), now);
    assert_eq!(ledger.used("g1", start, now, &running), 9000 + 7200);
    // Reading the day again keeps what ended meanwhile; a deleted task's time goes.
    ledger.read("g1", start, []);
    assert_eq!(ledger.used("g1", start, now, &running[1..]), 9000 + 7200);
    ledger.forget("t3");
    assert_eq!(ledger.used("g1", start, now, &running[1..]), 9000 + 3600);
    // The next day: read again, from nothing.
    let tomorrow = at("2026-11-29T00:00:00Z");
    assert!(!ledger.knows("g1", tomorrow));
    ledger.read("g1", tomorrow, []);
    assert_eq!(
        ledger.used("g1", tomorrow, at("2026-11-29T01:00:00Z"), &[]),
        0
    );
    assert_eq!(ledger.used("g2", start, now, &[]), 0, "another team");
}

#[test]
fn a_team_is_held_until_midnight_once_its_hours_are_used() {
    let next = at("2026-11-29T00:00:00Z");
    assert_eq!(held_until(3599, 1, next), None);
    assert_eq!(held_until(3600, 1, next), Some(next));
    assert_eq!(held_until(8 * 3600 + 1, 8, next), Some(next));
}

#[test]
fn the_goal_limit_says_how_many_more_fit() {
    assert_eq!(goal_refusal(10, 7, 3), None);
    assert_eq!(
        goal_refusal(10, 8, 3).unwrap(),
        "The user allows at most 10 tasks in this goal and it has 8; these 3 would make 11. \
         You can hand out 2 more. Do the rest with fewer, larger tasks, or ask the user to raise \
         the limit in Claude Manager (the team's dispatch settings); do not get around it."
    );
    assert!(
        goal_refusal(5, 6, 1)
            .unwrap()
            .contains("You can hand out 0 more.")
    );
}

/// With the team fixture, whose paths are a Mac's.
#[cfg(unix)]
mod with_store {
    use cm_proto::{
        TeamAttempt, TeamAttemptCause, TeamCreated, TeamHistoryEntry, TeamJobState, TeamPriority,
        TeamSpeaker, TeamWorker,
    };
    use jiff::tz::{Offset, TimeZone};
    use jiff::{SignedDuration, Timestamp};
    use pretty_assertions::assert_eq;

    use super::super::*;
    use crate::team::scheduler::roles::TeamView;

    /// A zone in which `now` is noon: the test's day never crosses midnight.
    fn noon_zone(now: Timestamp) -> TimeZone {
        let seconds_today = now.as_second().rem_euclid(86_400);
        let offset = i32::try_from(43_200 - seconds_today).unwrap();
        TimeZone::fixed(Offset::from_seconds(offset).unwrap())
    }

    fn run(worker: TeamWorker, started: Timestamp, ended: Timestamp) -> TeamHistoryEntry {
        TeamHistoryEntry::Attempt(Box::new(TeamAttempt {
            worker,
            cause: TeamAttemptCause::Task,
            answers: None,
            by: None,
            session: None,
            branch: String::new(),
            base: String::new(),
            head: None,
            started_at: started,
            ended_at: ended,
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

    #[tokio::test]
    async fn todays_runs_are_read_from_the_history_again_after_a_restart() {
        use crate::team::roles::pack::tests::{TEAM, role_task};
        let fixture = crate::team::tests::fixture().await;
        role_task(&fixture, "t0001").await;
        let now = Timestamp::now();
        let zone = noon_zone(now);
        let lucky = TeamWorker {
            helper: Some(fixture.helper),
            agent: None,
            name: "Lucky".into(),
        };
        // Two hours today, and one that ended before midnight.
        fixture
            .team
            .add_history(
                "t0001",
                run(
                    lucky.clone(),
                    now - SignedDuration::from_hours(3),
                    now - SignedDuration::from_hours(1),
                ),
            )
            .await;
        fixture
            .team
            .add_history(
                "t0001",
                run(
                    lucky,
                    now - SignedDuration::from_hours(14),
                    now - SignedDuration::from_hours(13),
                ),
            )
            .await;
        let mut policy = cm_proto::TeamDispatchPolicy {
            daily_run_hours: Some(2),
            ..cm_proto::TeamDispatchPolicy::default()
        };
        let views = |policy| {
            HashMap::from([(
                TEAM.to_owned(),
                TeamView {
                    policy,
                    ..TeamView::default()
                },
            )])
        };
        let (_, midnight) = local_day(now, &zone);
        let mut held = views(policy);
        fixture.team.hold_to_budgets(&mut held, now, &zone).await;
        assert_eq!(held[TEAM].budget_until, Some(midnight));
        // A restart forgets the day: it is read again.
        fixture.team.board().budgets = Ledger::default();
        let mut again = views(policy);
        fixture.team.hold_to_budgets(&mut again, now, &zone).await;
        assert_eq!(again[TEAM].budget_until, Some(midnight));
        // Raised, or without a limit: nothing holds it.
        policy.daily_run_hours = Some(3);
        let mut raised = views(policy);
        fixture.team.hold_to_budgets(&mut raised, now, &zone).await;
        assert_eq!(raised[TEAM].budget_until, None);
        let mut free = views(cm_proto::TeamDispatchPolicy::default());
        fixture.team.hold_to_budgets(&mut free, now, &zone).await;
        assert_eq!(free[TEAM].budget_until, None);
        // A run that ends now adds to the day.
        fixture
            .team
            .run_ended("t0001", now - SignedDuration::from_hours(1), now);
        let mut more = views(policy);
        fixture.team.hold_to_budgets(&mut more, now, &zone).await;
        assert_eq!(more[TEAM].budget_until, Some(midnight));
    }

    #[tokio::test]
    async fn a_goals_tasks_are_counted_without_claude_managers_own() {
        use crate::team::roles::pack::tests::{role_task, role_team};
        let fixture = crate::team::tests::fixture().await;
        for id in ["t0001", "t0002", "t0003"] {
            role_task(&fixture, id).await;
            fixture
                .team
                .change(id, false, |entry| {
                    entry.job.place.as_mut().unwrap().goal = Some("oaaaaa".into());
                })
                .await;
            fixture.team.save(id).await;
        }
        // t0003 is an integration task Claude Manager handed out.
        for (id, by) in [
            ("t0001", TeamSpeaker::Leader),
            ("t0002", TeamSpeaker::User),
            ("t0003", TeamSpeaker::Check),
        ] {
            fixture
                .team
                .add_history(
                    id,
                    TeamHistoryEntry::Created(TeamCreated {
                        by,
                        lead: None,
                        priority: TeamPriority::Normal,
                        at: Timestamp::now(),
                    }),
                )
                .await;
        }
        let mut team = role_team();
        assert_eq!(
            fixture.team.goal_task_refusal(&team, "oaaaaa", 50).await,
            None,
            "no limit"
        );
        team.dispatch.goal_max_tasks = Some(3);
        assert_eq!(
            fixture.team.goal_task_refusal(&team, "oaaaaa", 1).await,
            None
        );
        let refused = fixture
            .team
            .goal_task_refusal(&team, "oaaaaa", 2)
            .await
            .unwrap();
        assert!(
            refused.starts_with(
                "The user allows at most 3 tasks in this goal and it has 2; these 2 would make 4. \
                 You can hand out 1 more."
            ),
            "{refused}"
        );
        assert_eq!(
            fixture.team.goal_task_refusal(&team, "obbbbb", 3).await,
            None
        );
        assert_eq!(
            fixture.team.goal_task_refusal(&team, "oaaaaa", 0).await,
            None
        );
    }
}
