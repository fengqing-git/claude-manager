//! Phase 2 of automatic dispatch through the protocol (`docs/team-dispatch.md`〈第 2 階段〉):
//! the integration branches a team's goals keep, and the methods parts A2 and B2 implement.
//! The merge queue runs here on a real git repository in a temporary folder, with the simulated
//! accounts running git on this computer: a goal's task starts from its integration branch, is
//! merged once accepted, and the person lands the branch.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! team_integration` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use cm_client::Client;
use cm_proto::{
    ErrorCode, Event, LandTeamGoal, NewTeam, SetTeamsProject, Team, TeamCheckDef, TeamCheckWhen,
    TeamIntegration, TeamIntegrationState, TeamJob, TeamJobState, TeamJobTarget, TeamMergeState,
    TeamTarget, method,
};
use cm_store::{Store, TeamGoalRecord, TeamIntegrationRecord, TeamMergeItemRecord};
use common::{TestDaemon, canonical, create_instance, next_event, project_dir, share};
use jiff::Timestamp;
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup, git, session};

async fn new_team(client: &Client, folders: Vec<String>) -> Team {
    client
        .call::<method::TeamsCreate>(NewTeam {
            name: "Editor".into(),
            folders,
            with_presets: true,
        })
        .await
        .unwrap()
}

/// What the merge queue keeps, written where it keeps it: nothing writes it before part A2.
fn keep_integration(daemon: &TestDaemon, team: &str) {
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
    store
        .save_team_integration(&TeamIntegrationRecord {
            team: team.into(),
            goal: "oaaaaa".into(),
            repository: "/repo".into(),
            branch: "cm/goal/oaaaaa".into(),
            base: "b".repeat(40),
            head: Some("c".repeat(40)),
            work_branch: Some("main".into()),
            synced: Some("b".repeat(40)),
            worktree: None,
            state: "conflict".into(),
            problem: None,
            note: None,
            last_check: None,
            final_rounds: 0,
            landed: None,
            created_at: at,
            updated_at: at,
        })
        .unwrap();
    store
        .save_team_merge_item(&TeamMergeItemRecord {
            job: "t0001".into(),
            goal: "oaaaaa".into(),
            repository: "/repo".into(),
            state: "conflict".into(),
            commit: "a".repeat(40),
            queued_at: at,
            at,
            conflict_files: vec!["src/codec.rs".into()],
            integration_job: Some("t0002".into()),
            rounds: 1,
            merge_commit: None,
            note: None,
        })
        .unwrap();
}

#[tokio::test]
async fn a_teams_integration_branches_are_read_as_the_queue_keeps_them() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client, Vec::new()).await;
    let target = TeamTarget {
        team: team.id.clone(),
    };
    assert!(
        client
            .call::<method::TeamsIntegrations>(target.clone())
            .await
            .unwrap()
            .is_empty()
    );
    keep_integration(&daemon, &team.id);
    let integrations = client
        .call::<method::TeamsIntegrations>(target)
        .await
        .unwrap();
    assert_eq!(integrations.len(), 1);
    let integration = &integrations[0];
    assert_eq!(integration.branch, "cm/goal/oaaaaa");
    assert_eq!(integration.state, TeamIntegrationState::Conflict);
    assert_eq!(integration.work_branch.as_deref(), Some("main"));
    assert_eq!(integration.items.len(), 1);
    assert_eq!(integration.items[0].state, TeamMergeState::Conflict);
    assert_eq!(integration.items[0].conflict_files, ["src/codec.rs"]);
    assert_eq!(
        integration.items[0].integration_job.as_deref(),
        Some("t0002")
    );

    let missing = client
        .call::<method::TeamsIntegrations>(TeamTarget {
            team: "gzzzzz".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    let malformed = client
        .call::<method::TeamsIntegrations>(TeamTarget {
            team: "../x".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(malformed.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn landing_and_retrying_refuse_what_they_cannot_find() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let land = client
        .call::<method::TeamsLandGoal>(LandTeamGoal {
            goal: "oaaaaa".into(),
            repository: "/repo".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(land.code, ErrorCode::NotFound);
    let not_a_goal = client
        .call::<method::TeamsLandGoal>(LandTeamGoal {
            goal: "t0001".into(),
            repository: "/repo".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(not_a_goal.params["field"], "goal");
    let retry = client
        .call::<method::TeamsRetryMerge>(TeamJobTarget {
            job: "t0001".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(retry.code, ErrorCode::NotFound);
}

/// A goal kept as 監工's conversation would have made it, led by Main.
fn keep_goal(factory: &Factory, team: &str) {
    let mut store = Store::open(&factory.daemon().paths.state_db()).unwrap();
    let at = Timestamp::now();
    store
        .save_team_goal(&TeamGoalRecord {
            id: GOAL.into(),
            team: team.into(),
            title: "Ship the codec".into(),
            folder: factory.repo.display().to_string(),
            session: None,
            lead: Some(factory.main),
            state: "running".into(),
            is_archived: false,
            lead_changes: "[]".into(),
            created_at: at,
            updated_at: at,
        })
        .unwrap();
}

const GOAL: &str = "oabc12";

async fn integrations(factory: &Factory, team: &str) -> Vec<TeamIntegration> {
    factory
        .client
        .call::<method::TeamsIntegrations>(TeamTarget { team: team.into() })
        .await
        .unwrap()
}

/// The whole round through the protocol: the task starts from the goal's new integration
/// branch, its accepted commit is merged with a merge commit, the final checks (none) pass,
/// and the person lands the branch on `main` by a fast-forward. Nothing is pushed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_goals_task_starts_from_its_branch_is_merged_and_lands() {
    let mut factory = Factory::start(Setup::default()).await;
    let data = factory.daemon().paths.data_dir().to_owned();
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
    keep_goal(&factory, &team);
    let start = git(&factory.repo, &["rev-parse", "HEAD"]);
    let listener = factory.daemon().client().await;
    let mut events = listener.subscribe(None).await.unwrap();

    let created: Vec<TeamJob> = serde_json::from_value(
        factory
            .ok(
                "teams.createTasks",
                json!({"team": team, "goal": GOAL, "folder": repo, "tasks": [
                    {"title": "Codec", "task": "Write the codec", "role": "coding"},
                ]}),
            )
            .await,
    )
    .unwrap();
    let id = created[0].id.clone();
    let mut run = factory.workers.take_job(&id).await;
    let made = integrations(&factory, &team).await;
    assert_eq!(made.len(), 1, "made as the goal's first task started");
    assert_eq!(made[0].branch, "cm/goal/oabc12");
    assert_eq!(made[0].base, start);
    assert_eq!(made[0].work_branch.as_deref(), Some("main"));
    assert_eq!(factory.job(&id).await.base.as_deref(), Some(start.as_str()));
    assert_eq!(git(&factory.repo, &["rev-parse", "cm/goal/oabc12"]), start);

    let conversation = session();
    run.start(&conversation);
    factory.commit_in(&run.cwd, "codec.rs", "Codec");
    run.report(&conversation, "## Done\nThe codec works.");
    factory.until_state(&id, TeamJobState::Review).await;
    factory.accept(&id, "Good.").await;
    cm_daemon::testing::queue_merge(&data, &id).await.unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::TeamsIntegration(integration)
            if integration.items.iter().any(|item| item.state == TeamMergeState::Merged))
    })
    .await;
    let passed = factory
        .until(&id, "merged", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.flow.merge.as_ref())
                .is_some_and(|merge| merge.state == TeamMergeState::Merged)
        })
        .await;
    let head = git(&factory.repo, &["rev-parse", "cm/goal/oabc12"]);
    let merge = passed.place.unwrap().flow.merge.unwrap();
    assert_eq!(merge.merge_commit.as_deref(), Some(head.as_str()));
    assert_eq!(
        git(&factory.repo, &["log", "-1", "--format=%s", &head]),
        "Merge \"Codec\""
    );
    let integration = loop {
        let found = integrations(&factory, &team).await.remove(0);
        if found.state == TeamIntegrationState::Passed {
            break found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    assert_eq!(integration.head.as_deref(), Some(head.as_str()));
    // The task's card says it is merged (`team.jobs`, `place.merge` on the wire), and still does
    // once the daemon has started again.
    let merge_on_card = async |factory: &Factory| -> Value {
        let jobs = factory.ok("team.jobs", Value::Null).await;
        jobs.as_array()
            .unwrap()
            .iter()
            .find(|job| job["id"] == id.as_str())
            .unwrap()["place"]["merge"]
            .clone()
    };
    assert_eq!(merge_on_card(&factory).await["state"], "merged");
    assert_eq!(merge_on_card(&factory).await["mergeCommit"], head.as_str());
    factory.restart().await;
    assert_eq!(
        merge_on_card(&factory).await["state"],
        "merged",
        "after a restart too"
    );
    let typed = factory.job(&id).await.place.unwrap().flow.merge.unwrap();
    assert_eq!(typed.state, TeamMergeState::Merged);

    let not_retryable = factory
        .client
        .call::<method::TeamsRetryMerge>(TeamJobTarget { job: id.clone() })
        .await
        .unwrap_err();
    assert_eq!(not_retryable.params["reason"], "not_retryable");

    let landed = factory
        .client
        .call::<method::TeamsLandGoal>(LandTeamGoal {
            goal: GOAL.into(),
            repository: repo.clone(),
        })
        .await
        .unwrap();
    assert_eq!(landed.state, TeamIntegrationState::Landed);
    assert!(landed.landed.as_ref().unwrap().is_fast_forward);
    assert_eq!(git(&factory.repo, &["rev-parse", "main"]), head);
    assert!(factory.repo.join("codec.rs").exists());
    let again = factory
        .client
        .call::<method::TeamsLandGoal>(LandTeamGoal {
            goal: GOAL.into(),
            repository: repo,
        })
        .await
        .unwrap_err();
    assert_eq!(again.params["reason"], "nothing_to_land");
    factory.stop().await;
}

/// The project's old check command is the check `default` of its list, both ways: setting the
/// command shows in the list, and a list's `default` is the command older apps see.
#[tokio::test]
async fn a_projects_check_command_shows_as_its_default_check() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let work = create_instance(&client, "Work", None).await.instance.id;
    let project = project_dir();
    let repository = project.path().join("app");
    std::fs::create_dir_all(repository.join(".git")).unwrap();
    share(&client, project.path(), work).await;
    let root = canonical(project.path());
    let team = new_team(&client, vec![root.join("app").display().to_string()]).await;
    let set = |command: Option<&str>, timeout: Option<u32>, checks: Option<Vec<TeamCheckDef>>| {
        SetTeamsProject {
            team: team.id.clone(),
            folder: repository.display().to_string(),
            check_command: command.map(Into::into),
            check_timeout_minutes: timeout,
            checks,
        }
    };
    let saved = client
        .call::<method::TeamsSetProject>(set(Some("just test"), Some(12), None))
        .await
        .unwrap();
    let default = TeamCheckDef {
        id: "default".into(),
        name: None,
        command: "just test".into(),
        timeout_minutes: 12,
        platform: None,
        when: vec![TeamCheckWhen::Task],
    };
    assert_eq!(saved.checks, std::slice::from_ref(&default));
    let projects = client
        .call::<method::TeamsProjects>(TeamTarget {
            team: team.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(projects[0].checks, std::slice::from_ref(&default));

    // A list whose `default` runs something else: older apps see that command.
    let lint = TeamCheckDef {
        command: "just lint".into(),
        when: vec![TeamCheckWhen::Task, TeamCheckWhen::Merge],
        ..default.clone()
    };
    let listed = client
        .call::<method::TeamsSetProject>(set(None, None, Some(vec![lint.clone()])))
        .await
        .unwrap();
    assert_eq!(listed.checks, std::slice::from_ref(&lint));
    assert_eq!(listed.check_command.as_deref(), Some("just lint"));
    let both = client
        .call::<method::TeamsSetProject>(set(None, Some(12), Some(vec![default])))
        .await
        .unwrap_err();
    assert_eq!(
        both.params["reason"], "both",
        "a list says its own time limits"
    );
    let removed = client
        .call::<method::TeamsSetProject>(set(Some(""), Some(12), None))
        .await
        .unwrap();
    assert!(removed.checks.is_empty());
}
