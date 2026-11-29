//! Phase 3 of automatic dispatch through the protocol (`docs/team-dispatch.md`〈第 3 階段〉):
//! each worker's record (`teams.outcomes`), a team's budgets in its dispatch policy, and with
//! the simulated runtime and the workers the test plays (Main leads, Alpha codes, Codex on this
//! computer): platforms as a hard condition, a task's outcome kept for its member once it is
//! accepted, and a team that used its hours of task runs today.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test team_learning`
//! (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_client::Client;
use cm_proto::{
    ErrorCode, NewTeam, ProfileClass, SetTeamDispatchPolicy, SetTeamMembers, Team, TeamAttempt,
    TeamAttemptCause, TeamFallbackStep, TeamHistoryEntry, TeamJob, TeamJobState, TeamMemberRef,
    TeamMemberSetting, TeamOutcomesQuery, TeamPlacementFactor, TeamSuggestionAction,
    TeamWaitReason, TeamWorker, WorkKind, WorkPlatform, method,
};
use cm_store::{Store, TeamOutcomeDelta, TeamWorkerRecord};
use common::{TestDaemon, create_instance};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup, session};

async fn new_team(client: &Client) -> Team {
    client
        .call::<method::TeamsCreate>(NewTeam {
            name: "Editor".into(),
            folders: Vec::new(),
            with_presets: true,
        })
        .await
        .unwrap()
}

fn policy(team: &str) -> SetTeamDispatchPolicy {
    SetTeamDispatchPolicy {
        team: team.into(),
        cost: None,
        allow_borrowing: None,
        cross_review: None,
        lead_does_small: None,
        lead_max_minutes: None,
        max_running: None,
        daily_run_hours: None,
        goal_max_tasks: None,
    }
}

/// What part A3's bookkeeping keeps, written where it keeps it: nothing records outcomes yet.
fn record_outcomes(daemon: &TestDaemon, worker: TeamWorkerRecord, kind: &str, count: u32) {
    let mut store = Store::open(&daemon.paths.state_db()).unwrap();
    for _ in 0..count {
        let kept = store
            .add_team_outcome(&TeamOutcomeDelta {
                worker: worker.clone(),
                class: "claude_opus".into(),
                kind: kind.into(),
                is_accepted: true,
                is_first_pass: true,
                rounds: 1,
                seconds: 1200,
                at: Timestamp::now(),
            })
            .unwrap();
        assert!(kept);
    }
}

#[tokio::test]
async fn records_are_read_per_worker_class_and_kind_for_a_team_or_everyone() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    assert!(
        client
            .call::<method::TeamsOutcomes>(TeamOutcomesQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
    let member = create_instance(&client, "Member", None).await.instance.id;
    let outsider = create_instance(&client, "Outsider", None).await.instance.id;
    let team = new_team(&client).await;
    client
        .call::<method::TeamsSetMembers>(SetTeamMembers {
            team: team.id.clone(),
            role: "coding".into(),
            members: vec![TeamMemberSetting {
                worker: TeamMemberRef::Account(member),
                concurrency: 1,
                model: None,
                effort: None,
            }],
        })
        .await
        .unwrap();
    record_outcomes(&daemon, TeamWorkerRecord::Account(member), "algorithm", 3);
    record_outcomes(&daemon, TeamWorkerRecord::Account(member), "frontend", 1);
    record_outcomes(&daemon, TeamWorkerRecord::Account(outsider), "algorithm", 1);

    let everyone = client
        .call::<method::TeamsOutcomes>(TeamOutcomesQuery::default())
        .await
        .unwrap();
    assert_eq!(everyone.len(), 3);
    let mine = client
        .call::<method::TeamsOutcomes>(TeamOutcomesQuery {
            team: Some(team.id.clone()),
        })
        .await
        .unwrap();
    let kinds: Vec<_> = mine.iter().map(|stat| stat.kind).collect();
    assert_eq!(
        kinds,
        [WorkKind::Algorithm, WorkKind::Frontend],
        "in the kinds' order"
    );
    let algorithm = &mine[0];
    assert_eq!(algorithm.worker, TeamMemberRef::Account(member));
    assert_eq!(algorithm.class, ProfileClass::ClaudeOpus);
    assert_eq!(algorithm.tasks, 3);
    assert_eq!(algorithm.first_pass_percent, 100);
    assert_eq!(algorithm.rounds_tenths, 10);
    assert_eq!(algorithm.average_minutes, Some(20));
    assert!(!algorithm.is_strong, "Opus's defaults leave algorithms out");
    assert_eq!(algorithm.capability, Some(656));
    assert!(algorithm.is_capable, "three clean tasks make it able");
    let frontend = &mine[1];
    assert!(frontend.is_strong && frontend.is_capable);
    assert_eq!(frontend.capability, None, "one task is not enough to count");

    let missing = client
        .call::<method::TeamsOutcomes>(TeamOutcomesQuery {
            team: Some("gzzzzz".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    let malformed = client
        .call::<method::TeamsOutcomes>(TeamOutcomesQuery {
            team: Some("../x".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(malformed.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn a_teams_budgets_are_set_and_removed_with_its_policy() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client).await;
    assert_eq!(team.dispatch.daily_run_hours, None);
    assert_eq!(team.dispatch.goal_max_tasks, None);
    let set = client
        .call::<method::TeamsSetDispatchPolicy>(SetTeamDispatchPolicy {
            daily_run_hours: Some(8),
            goal_max_tasks: Some(40),
            ..policy(&team.id)
        })
        .await
        .unwrap();
    assert_eq!(set.dispatch.daily_run_hours, Some(8));
    assert_eq!(set.dispatch.goal_max_tasks, Some(40));
    let kept = client
        .call::<method::TeamsSetDispatchPolicy>(SetTeamDispatchPolicy {
            goal_max_tasks: Some(0),
            ..policy(&team.id)
        })
        .await
        .unwrap();
    assert_eq!(kept.dispatch.daily_run_hours, Some(8), "kept");
    assert_eq!(kept.dispatch.goal_max_tasks, None, "0 removes the limit");
    for refused in [
        SetTeamDispatchPolicy {
            daily_run_hours: Some(1001),
            ..policy(&team.id)
        },
        SetTeamDispatchPolicy {
            goal_max_tasks: Some(2001),
            ..policy(&team.id)
        },
    ] {
        let error = client
            .call::<method::TeamsSetDispatchPolicy>(refused)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.params["reason"], "out_of_range");
    }
    let listed = client.call::<method::TeamsList>(()).await.unwrap();
    assert_eq!(listed[0].dispatch, kept.dispatch);
}

/// A team over the factory's repository with its factory off: Main leads, Alpha codes.
async fn coding_team(factory: &Factory) -> String {
    let team = factory
        .ok(
            "teams.create",
            json!({"name": "Editor", "folders": [factory.repo.to_str().unwrap()], "withPresets": true}),
        )
        .await;
    let id = team["id"].as_str().unwrap().to_owned();
    factory
        .ok("teams.update", json!({"team": id, "factoryRunning": false}))
        .await;
    for (role, account) in [("lead", factory.main), ("coding", factory.alpha)] {
        factory
            .ok(
                "teams.setMembers",
                json!({"team": id, "role": role, "members": [
                    {"worker": {"account": account}, "concurrency": 1},
                ]}),
            )
            .await;
    }
    id
}

async fn create_tasks(factory: &Factory, team: &str, tasks: Value) -> Result<Vec<TeamJob>, String> {
    factory
        .call(
            "teams.createTasks",
            json!({"team": team, "folder": factory.repo.to_str().unwrap(), "tasks": tasks}),
        )
        .await
        .map(|created| serde_json::from_value(created).unwrap())
        .map_err(|error| error.message)
}

async fn run_factory(factory: &Factory, team: &str, running: bool) {
    factory
        .ok(
            "teams.update",
            json!({"team": team, "factoryRunning": running}),
        )
        .await;
}

async fn set_policy(factory: &Factory, params: SetTeamDispatchPolicy) -> Team {
    factory
        .client
        .call::<method::TeamsSetDispatchPolicy>(params)
        .await
        .unwrap()
}

fn placement_of(job: &TeamJob) -> cm_proto::TeamPlacement {
    job.place
        .as_ref()
        .and_then(|place| place.placement.clone())
        .unwrap_or_else(|| panic!("{} has a placement: {job:#?}", job.id))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tasks_platform_decides_who_may_take_it() {
    let factory = Factory::start(Setup::default()).await;
    let team = coding_team(&factory).await;
    // Alpha's builds run in its Linux only.
    let build_in =
        |place: &'static str| json!({"id": factory.alpha, "patch": {"buildPlace": place}});
    factory.ok("instance.update", build_in("linux")).await;
    // Nobody on a Mac builds for Windows: the whole call is refused.
    let refused = create_tasks(
        &factory,
        &team,
        json!([
            {"title": "Fine", "task": "Do it", "work": {"kind": "algorithm"}},
            {"title": "Installer", "task": "Do it", "work": {"kind": "devops", "platform": "windows"}},
        ]),
    )
    .await
    .unwrap_err();
    assert!(
        refused.contains("this computer is a Mac: nobody here can build or test for windows"),
        "{refused}"
    );
    let created = create_tasks(
        &factory,
        &team,
        json!([
            {"title": "Mac codec", "task": "Do it", "work": {"kind": "algorithm", "platform": "mac"}},
            {"title": "Both", "task": "Do it", "work": {"kind": "algorithm", "platform": "linux_and_mac"}},
            {"title": "Linux", "task": "Do it", "work": {"kind": "algorithm", "platform": "linux"}},
        ]),
    )
    .await
    .unwrap();
    // Alpha works in Linux: the Mac task waits for the person's card offering Codex.
    let mac = placement_of(&created[0]);
    assert_eq!(mac.step, TeamFallbackStep::NeedsOwner);
    let card = factory
        .client
        .call::<method::TeamsSuggestions>(cm_proto::TeamTarget { team: team.clone() })
        .await
        .unwrap()
        .into_iter()
        .find(|card| Some(&card.id) == mac.suggestion.as_ref())
        .unwrap();
    let TeamSuggestionAction::AddMember { role, worker } = card.action else {
        panic!("{card:#?}");
    };
    assert_eq!((role.as_str(), worker.name.as_str()), ("coding", "Codex"));
    for both in &created[1..] {
        assert_eq!(placement_of(both).step, TeamFallbackStep::Role, "{both:#?}");
    }
    // Alpha's builds move to this computer: the Mac task goes to 程式設計 after all.
    factory.ok("instance.update", build_in("host")).await;
    let placed = factory
        .until(&created[0].id, "placed", |job| {
            placement_of(job).step != TeamFallbackStep::NeedsOwner
        })
        .await;
    assert_eq!(placement_of(&placed).step, TeamFallbackStep::Role);
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_accepted_task_is_kept_in_its_members_record() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = coding_team(&factory).await;
    let created = create_tasks(
        &factory,
        &team,
        json!([{"title": "Diff", "task": "Write the diff",
            "work": {"kind": "algorithm", "platform": "linux"}}]),
    )
    .await
    .unwrap();
    let id = created[0].id.clone();
    run_factory(&factory, &team, true).await;
    let mut run = factory.workers.take_job(&id).await;
    let conversation = session();
    // The fake Claude Code says it runs Haiku.
    run.start(&conversation);
    factory.commit_in(&run.cwd, "diff.rs", "Write the diff");
    run.report(&conversation, "## What I did\nWrote the diff.");
    let reported = factory.until_state(&id, TeamJobState::Review).await;
    assert!(
        placement_of(&reported)
            .factors
            .contains(&TeamPlacementFactor::Platform {
                platform: WorkPlatform::Linux
            }),
        "{reported:#?}"
    );
    assert!(
        factory
            .client
            .call::<method::TeamsOutcomes>(TeamOutcomesQuery::default())
            .await
            .unwrap()
            .is_empty(),
        "nothing before it is accepted"
    );
    factory.accept(&id, "Good").await;
    let stats = factory
        .client
        .call::<method::TeamsOutcomes>(TeamOutcomesQuery {
            team: Some(team.clone()),
        })
        .await
        .unwrap();
    assert_eq!(stats.len(), 1, "{stats:#?}");
    let stat = &stats[0];
    assert_eq!(stat.worker, TeamMemberRef::Account(factory.alpha));
    assert_eq!(
        stat.class,
        ProfileClass::ClaudeHaiku,
        "the model its run reported"
    );
    assert_eq!(stat.kind, WorkKind::Algorithm);
    assert_eq!(stat.tasks, 1);
    assert_eq!(stat.first_pass_percent, 100);
    assert_eq!(stat.rounds_tenths, 10);
    assert_eq!(stat.capability, None, "one task is not enough");
    assert!(!stat.is_capable);
    // Kept across a restart.
    factory.restart().await;
    let again = factory
        .client
        .call::<method::TeamsOutcomes>(TeamOutcomesQuery::default())
        .await
        .unwrap();
    assert_eq!(again.len(), 1);
    factory.stop().await;
}

/// `count` runs of task `job` from `from` to `to`, kept in its history as the daemon keeps them.
fn add_runs(factory: &Factory, job: &str, from: Timestamp, to: Timestamp, count: u32) {
    let mut store = Store::open(&factory.daemon().paths.state_db()).unwrap();
    let entry = TeamHistoryEntry::Attempt(Box::new(TeamAttempt {
        worker: TeamWorker {
            helper: Some(factory.alpha),
            agent: None,
            name: "Alpha".into(),
        },
        cause: TeamAttemptCause::Task,
        answers: None,
        by: None,
        session: None,
        branch: String::new(),
        base: String::new(),
        head: None,
        started_at: from,
        ended_at: to,
        outcome: TeamJobState::Paused,
        note: None,
        note_kind: None,
        report: None,
        changed_files: None,
        diff_stat: None,
        commits: Vec::new(),
        worked_seconds: 0,
        tokens: None,
    }));
    let body = serde_json::to_string(&entry).unwrap();
    for _ in 0..count {
        store
            .add_team_history(job, "attempt", &body, Timestamp::now())
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_team_that_used_its_hours_today_starts_nothing_until_midnight_or_a_raise() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = coding_team(&factory).await;
    let created = create_tasks(
        &factory,
        &team,
        json!([
            {"title": "Earlier", "task": "Do it", "role": "coding"},
            {"title": "Next", "task": "Do it", "role": "coding"},
        ]),
    )
    .await
    .unwrap();
    let (earlier, next) = (created[0].id.clone(), created[1].id.clone());
    factory.ok("team.cancel", json!({"job": earlier})).await;
    // More than an hour of runs since this computer's midnight, however late it is.
    let now = jiff::Zoned::now();
    let midnight = now.start_of_day().unwrap().timestamp();
    let tomorrow = now.tomorrow().unwrap().start_of_day().unwrap().timestamp();
    let ended = Timestamp::now() - SignedDuration::from_secs(1);
    let each = ended.duration_since(midnight).as_secs().max(1);
    let runs = u32::try_from(3600 / each + 2).unwrap();
    add_runs(&factory, &earlier, midnight, ended, runs);
    set_policy(
        &factory,
        SetTeamDispatchPolicy {
            daily_run_hours: Some(1),
            ..policy(&team)
        },
    )
    .await;
    run_factory(&factory, &team, true).await;
    let is_held = |job: &TeamJob| {
        job.waiting
            .as_ref()
            .is_some_and(|waiting| waiting.reason == TeamWaitReason::BudgetReached)
    };
    let held = factory.until(&next, "held by the hours", is_held).await;
    assert_eq!(held.waiting.unwrap().until, Some(tomorrow));
    assert!(
        !factory
            .workers
            .starts_within(&next, Duration::from_millis(300))
            .await
    );
    // A restart reads the day again from the history.
    factory.restart().await;
    factory.until(&next, "held again", is_held).await;
    // The person raises the limit: it starts at once.
    set_policy(
        &factory,
        SetTeamDispatchPolicy {
            daily_run_hours: Some(0),
            ..policy(&team)
        },
    )
    .await;
    let run = factory.workers.take_job(&next).await;
    assert!(run.is_for(&next));
    factory.stop().await;
}
