//! A goal's acceptance matrix through the protocol (`docs/team-dispatch.md`〈驗收矩陣〉): what the
//! store keeps is read as it is; the person sets it from the project's list of checks; and a
//! goal's final acceptance runs every cell on a real repository in a temporary folder, the
//! simulated accounts running Linux's cells on this computer in the checks worktree and this
//! computer's in a worktree of their own.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test team_matrix`
//! (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use cm_client::Client;
use cm_proto::{
    ErrorCode, Event, NewTeam, SetTeamGoalMatrix, SetTeamsProject, Team, TeamCheckDef,
    TeamCheckOutcome, TeamCheckWhen, TeamGoalMatrix, TeamIntegration, TeamIntegrationState,
    TeamJob, TeamJobState, TeamMatrixCell, TeamSpeaker, TeamTarget, WorkPlatform, method,
};
use cm_store::{Store, TeamGoalRecord, TeamMatrixCellRecord, TeamMatrixResultRecord};
use common::{TestDaemon, next_event};
use jiff::Timestamp;
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup, git, session};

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

/// A goal with a matrix and one run's results, written where part B3 keeps them.
fn keep_matrix(daemon: &TestDaemon, team: &str) {
    let mut store = Store::open(&daemon.paths.state_db()).unwrap();
    let at = Timestamp::from_second(1_800_000_000).unwrap();
    store
        .save_team_goal(&TeamGoalRecord {
            id: "oaaaaa".into(),
            team: team.into(),
            title: "Ship the editor".into(),
            folder: "/repo".into(),
            session: None,
            lead: None,
            state: "idle".into(),
            is_archived: false,
            lead_changes: "[]".into(),
            created_at: at,
            updated_at: at,
        })
        .unwrap();
    let cell = |platform: &str, check: &str| TeamMatrixCellRecord {
        platform: platform.into(),
        check: check.into(),
    };
    store
        .set_team_goal_matrix(
            "oaaaaa",
            &[cell("linux", "unit"), cell("mac", "e2e")],
            "leader",
            at,
        )
        .unwrap();
    let result = |platform: &str, check: &str, outcome: &str| TeamMatrixResultRecord {
        platform: platform.into(),
        check: check.into(),
        outcome: outcome.into(),
        exit_code: Some(i32::from(outcome != "passed")),
        output: "…".into(),
        commit: "c".repeat(40),
        started_at: at,
        ended_at: at,
    };
    store
        .save_team_matrix_results(
            "oaaaaa",
            &[
                result("linux", "unit", "passed"),
                result("mac", "e2e", "failed"),
                result("linux", "lint", "passed"),
            ],
        )
        .unwrap();
}

#[tokio::test]
async fn a_teams_matrices_are_read_as_kept() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client).await;
    let target = TeamTarget {
        team: team.id.clone(),
    };
    assert!(
        client
            .call::<method::TeamsGoalMatrices>(target.clone())
            .await
            .unwrap()
            .is_empty()
    );
    keep_matrix(&daemon, &team.id);
    let matrices = client
        .call::<method::TeamsGoalMatrices>(target)
        .await
        .unwrap();
    assert_eq!(matrices.len(), 1);
    let matrix = &matrices[0];
    assert_eq!(matrix.goal, "oaaaaa");
    assert_eq!(
        matrix.cells,
        [
            TeamMatrixCell {
                platform: WorkPlatform::Linux,
                check: "unit".into(),
            },
            TeamMatrixCell {
                platform: WorkPlatform::Mac,
                check: "e2e".into(),
            },
        ]
    );
    assert_eq!(matrix.set_by, Some(TeamSpeaker::Leader));
    let outcomes: Vec<_> = matrix
        .results
        .iter()
        .map(|result| (result.platform, result.check.as_str(), result.outcome))
        .collect();
    assert_eq!(
        outcomes,
        [
            (WorkPlatform::Linux, "unit", TeamCheckOutcome::Passed),
            (WorkPlatform::Mac, "e2e", TeamCheckOutcome::Failed),
            (WorkPlatform::Linux, "lint", TeamCheckOutcome::Passed),
        ],
        "the project's own final check runs after the cells"
    );

    let missing = client
        .call::<method::TeamsGoalMatrices>(TeamTarget {
            team: "gzzzzz".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

const GOAL: &str = "oabc12";

/// A team over the factory's repository, Main leading and Alpha coding, with the project's
/// checks: `unit` and `e2e` (marked task), `e2e-mac` on Mac only, and `lint` at the end. The
/// commands print where they run.
async fn team_with_checks(factory: &Factory) -> String {
    let repo = factory.repo.display().to_string();
    let team = factory
        .ok(
            "teams.create",
            json!({"name": "Editor", "folders": [repo], "withPresets": true}),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (role, account) in [("lead", factory.main), ("coding", factory.alpha)] {
        factory
            .ok(
                "teams.setMembers",
                json!({"team": team, "role": role, "members": [
                    {"worker": {"account": account}, "concurrency": 1},
                ]}),
            )
            .await;
    }
    let def = |id: &str, command: &str, platform, when: TeamCheckWhen| TeamCheckDef {
        id: id.into(),
        name: None,
        command: command.into(),
        timeout_minutes: 2,
        platform,
        when: vec![when],
    };
    factory
        .client
        .call::<method::TeamsSetProject>(SetTeamsProject {
            team: team.clone(),
            folder: repo.clone(),
            check_command: None,
            check_timeout_minutes: None,
            checks: Some(vec![
                def("unit", "pwd; echo unit-ok", None, TeamCheckWhen::Task),
                def("e2e", "pwd; echo e2e-ok", None, TeamCheckWhen::Task),
                def(
                    "e2e-mac",
                    "true",
                    Some(WorkPlatform::Mac),
                    TeamCheckWhen::Merge,
                ),
                def("lint", "pwd; echo lint-ok", None, TeamCheckWhen::Final),
            ]),
        })
        .await
        .unwrap();
    let mut store = Store::open(&factory.daemon().paths.state_db()).unwrap();
    let at = Timestamp::now();
    store
        .save_team_goal(&TeamGoalRecord {
            id: GOAL.into(),
            team: team.clone(),
            title: "Ship the codec".into(),
            folder: repo,
            session: None,
            lead: Some(factory.main),
            state: "running".into(),
            is_archived: false,
            lead_changes: "[]".into(),
            created_at: at,
            updated_at: at,
        })
        .unwrap();
    team
}

async fn set_goal_matrix(
    factory: &Factory,
    goal: &str,
    cells: Value,
) -> Result<TeamGoalMatrix, cm_proto::ApiError> {
    let cells = serde_json::from_value(cells)
        .map_err(|error| cm_proto::ApiError::invalid_request(format!("not cells: {error}")))?;
    factory
        .client
        .call::<method::TeamsSetGoalMatrix>(SetTeamGoalMatrix {
            goal: goal.into(),
            cells,
        })
        .await
}

async fn set_matrix(factory: &Factory, cells: Value) -> Result<TeamGoalMatrix, cm_proto::ApiError> {
    set_goal_matrix(factory, GOAL, cells).await
}

async fn matrices(factory: &Factory, team: &str) -> Vec<TeamGoalMatrix> {
    factory
        .client
        .call::<method::TeamsGoalMatrices>(TeamTarget { team: team.into() })
        .await
        .unwrap()
}

/// Every refusal names the cell (`index`) and why (`reason`); the same cells change nothing
/// and say nothing; new cells clear the old results.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_sets_a_goals_matrix_from_the_projects_list() {
    let factory = Factory::start(Setup::default()).await;
    let team = team_with_checks(&factory).await;
    let listener = factory.daemon().client().await;
    let mut events = listener.subscribe(None).await.unwrap();
    let elsewhere = if cfg!(windows) { "mac" } else { "windows" };
    let too_many: Vec<Value> = (0..17)
        .map(|_| json!({"platform": "linux", "check": "unit"}))
        .collect();
    for (cells, reason, index) in [
        (
            json!([{"platform": "linux", "check": "fuzz"}]),
            "unknown_check",
            Some("0"),
        ),
        (
            json!([{"platform": "linux", "check": "Unit Tests"}]),
            "bad_id",
            Some("0"),
        ),
        (
            json!([{"platform": "linux", "check": "unit"}, {"platform": "linux", "check": "unit"}]),
            "repeated",
            Some("1"),
        ),
        (
            json!([{"platform": "linux", "check": "e2e-mac"}]),
            "platform_mismatch",
            Some("0"),
        ),
        (
            json!([{"platform": elsewhere, "check": "unit"}]),
            "platform_unavailable",
            Some("0"),
        ),
        (json!(too_many), "too_many", None),
    ] {
        let error = set_matrix(&factory, cells).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{reason}");
        assert_eq!(error.params["field"], "cells", "{reason}");
        assert_eq!(error.params["reason"], reason);
        assert_eq!(
            error.params.get("index").map(String::as_str),
            index,
            "{reason}"
        );
    }
    let missing = set_goal_matrix(&factory, "ozzzzz", json!([]))
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    let not_a_goal = factory
        .client
        .call::<method::TeamsSetGoalMatrix>(SetTeamGoalMatrix {
            goal: "t0001".into(),
            cells: Vec::new(),
        })
        .await
        .unwrap_err();
    assert_eq!(not_a_goal.params["field"], "goal");
    let set = set_matrix(&factory, json!([{"platform": "linux", "check": "unit"}]))
        .await
        .unwrap();
    assert_eq!(set.set_by, Some(TeamSpeaker::User));
    assert_eq!(set.cells.len(), 1);
    next_event(&mut events, |event| {
        matches!(event, Event::TeamsGoalMatrix(matrix) if matrix.goal == GOAL && matrix.cells.len() == 1)
    })
    .await;
    {
        let mut store = Store::open(&factory.daemon().paths.state_db()).unwrap();
        store
            .save_team_matrix_results(
                GOAL,
                &[TeamMatrixResultRecord {
                    platform: "linux".into(),
                    check: "unit".into(),
                    outcome: "passed".into(),
                    exit_code: Some(0),
                    output: "ok".into(),
                    commit: "c".repeat(40),
                    started_at: Timestamp::now(),
                    ended_at: Timestamp::now(),
                }],
            )
            .unwrap();
    }
    let same = set_matrix(&factory, json!([{"platform": "linux", "check": "unit"}]))
        .await
        .unwrap();
    assert_eq!(same.results.len(), 1, "the same cells keep their results");
    let changed = set_matrix(
        &factory,
        json!([{"platform": "linux", "check": "unit"}, {"platform": "linux", "check": "e2e"}]),
    )
    .await
    .unwrap();
    assert!(
        changed.results.is_empty(),
        "new cells clear the old results"
    );
    let told = next_event(
        &mut events,
        |event| matches!(event, Event::TeamsGoalMatrix(matrix) if matrix.goal == GOAL),
    )
    .await;
    let Event::TeamsGoalMatrix(told) = told else {
        unreachable!()
    };
    assert_eq!(told.cells.len(), 2, "no event came for the same cells");
    assert_eq!(matrices(&factory, &team).await[0].cells.len(), 2);
    let removed = set_matrix(&factory, json!([])).await.unwrap();
    assert!(removed.cells.is_empty());
    assert!(matrices(&factory, &team).await.is_empty());
    factory.stop().await;
}

async fn integration(factory: &Factory, team: &str) -> Option<TeamIntegration> {
    factory
        .client
        .call::<method::TeamsIntegrations>(TeamTarget { team: team.into() })
        .await
        .unwrap()
        .into_iter()
        .next()
}

/// The whole round: a task of the goal is accepted and merged, and the final acceptance runs
/// every cell, Linux's in the git account's Linux (the checks worktree), this computer's in
/// `cm-goal-<goal>-host`, and the project's final check no cell names; all passed, so the goal
/// passed. A new matrix runs it again.
#[cfg_attr(
    not(target_os = "macos"),
    ignore = "the cells of this computer are a Mac's"
)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_goals_final_acceptance_runs_every_cell_where_it_belongs() {
    let mut factory = Factory::start(Setup::default()).await;
    let data = factory.daemon().paths.data_dir().to_owned();
    let team = team_with_checks(&factory).await;
    set_matrix(
        &factory,
        json!([{"platform": "linux", "check": "unit"}, {"platform": "mac", "check": "e2e"}]),
    )
    .await
    .unwrap();
    let listener = factory.daemon().client().await;
    let mut events = listener.subscribe(None).await.unwrap();
    let repo = factory.repo.display().to_string();
    let created: Vec<TeamJob> = serde_json::from_value(
        factory
            .ok(
                "teams.createTasks",
                json!({"team": team, "goal": GOAL, "folder": repo, "tasks": [
                    {"title": "Codec", "task": "Write the codec", "role": "coding",
                        "work": {"platform": "linux_and_mac"}},
                ]}),
            )
            .await,
    )
    .unwrap();
    let id = created[0].id.clone();
    let mut run = factory.workers.take_job(&id).await;
    let conversation = session();
    run.start(&conversation);
    factory.commit_in(&run.cwd, "codec.rs", "Codec");
    run.report(&conversation, "## Done\nThe codec works on both.");
    // The task's own check (unit, marked task) runs as it reports.
    factory.until_state(&id, TeamJobState::Review).await;
    factory.accept(&id, "Good.").await;
    cm_daemon::testing::queue_merge(&data, &id).await.unwrap();
    let told = next_event(
        &mut events,
        |event| matches!(event, Event::TeamsGoalMatrix(matrix) if matrix.results.len() == 3),
    )
    .await;
    let Event::TeamsGoalMatrix(told) = told else {
        unreachable!()
    };
    let passed = loop {
        match integration(&factory, &team).await {
            Some(found) if found.state == TeamIntegrationState::Passed => break found,
            Some(found) => assert_ne!(found.state, TeamIntegrationState::Failed, "{found:#?}"),
            None => {}
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    let head = passed.head.clone().unwrap();
    assert_eq!(head, git(&factory.repo, &["rev-parse", "cm/goal/oabc12"]));
    let matrix = matrices(&factory, &team).await.remove(0);
    assert_eq!(matrix.results, told.results);
    let ran: Vec<(WorkPlatform, &str, TeamCheckOutcome)> = matrix
        .results
        .iter()
        .map(|result| (result.platform, result.check.as_str(), result.outcome))
        .collect();
    assert_eq!(
        ran,
        [
            (WorkPlatform::Linux, "unit", TeamCheckOutcome::Passed),
            (WorkPlatform::Mac, "e2e", TeamCheckOutcome::Passed),
            (WorkPlatform::Linux, "lint", TeamCheckOutcome::Passed),
        ]
    );
    assert!(matrix.results.iter().all(|result| result.commit == head));
    let linux = factory.repo.join(".claude/worktrees/cm-goal-oabc12");
    let host = factory.repo.join(".claude/worktrees/cm-goal-oabc12-host");
    let where_ran = |at: usize| matrix.results[at].output.lines().next().unwrap().to_owned();
    assert_eq!(where_ran(0), linux.display().to_string());
    assert_eq!(where_ran(1), host.display().to_string());
    assert_eq!(where_ran(2), linux.display().to_string());
    assert!(host.join("codec.rs").exists());
    assert_eq!(git(&host, &["rev-parse", "HEAD"]), head);
    let check = passed.last_check.unwrap();
    let ids: Vec<&str> = check
        .results
        .iter()
        .map(|result| result.id.as_str())
        .collect();
    assert_eq!(ids, ["unit", "e2e", "lint"]);

    // A new matrix runs the passed final acceptance again, with its own cells.
    set_matrix(&factory, json!([{"platform": "mac", "check": "unit"}]))
        .await
        .unwrap();
    let again = loop {
        let found = matrices(&factory, &team).await.remove(0);
        if found.results.len() == 2 {
            break found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    let ran: Vec<(WorkPlatform, &str)> = again
        .results
        .iter()
        .map(|result| (result.platform, result.check.as_str()))
        .collect();
    assert_eq!(
        ran,
        [(WorkPlatform::Mac, "unit"), (WorkPlatform::Linux, "lint")]
    );
    assert!(
        again.results[0]
            .output
            .starts_with(&host.display().to_string())
    );
    factory.stop().await;
}
