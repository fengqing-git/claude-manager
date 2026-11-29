//! A goal's lead hands out work end to end: its Claude Code calls the lead `team` tool
//! `create_tasks` through its own server, the task goes to a member of the role it names with
//! the goal and its conversation on it, the member's Claude Code (the scripted stand-in in a
//! simulated account) reports, and the report goes into the goal's conversation once it is idle.

use std::sync::Arc;
use std::time::Duration;

use cm_daemon::testing::{lead_tool, script_chats, time_leads};
use cm_platform::MemoryStore;
use cm_proto::{
    NewTeam, SetTeamMembers, StartTeamGoal, TeamActivityQuery, TeamActivityWhat, TeamGoal,
    TeamGoalState, TeamHistoryEntry, TeamJob, TeamJobState, TeamJobTarget, TeamMemberRef,
    TeamMemberSetting, TeamTarget, method,
};
use serde_json::json;

use crate::common::{canonical, project_dir};
use crate::support::{Leads, account, answered, entered, hello};
use crate::work_orders_support::daemon::Daemon;
use crate::work_orders_support::worker::Workers;
use crate::work_orders_support::{git, rpc};

const WAIT: Duration = Duration::from_secs(60);

async fn until<T>(what: &str, mut found: impl AsyncFnMut() -> Option<T>) -> T {
    tokio::time::timeout(WAIT, async {
        loop {
            if let Some(found) = found().await {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} in time"))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_hands_out_a_task_whose_report_comes_back_into_the_goal() {
    let root = tempfile::Builder::new().prefix("tl").tempdir().unwrap();
    let daemon = Daemon::start(
        root.path(),
        Arc::new(MemoryStore::new()),
        Duration::from_secs(60),
    )
    .await;
    let client = daemon.client().await;
    let data = daemon.paths.data_dir().to_owned();
    let mut workers = Workers::install(
        &root.path().join("ctl"),
        &[&data.join(cm_daemon::SCRIPTED_CLAUDE)],
    );
    let work = account(&client, "Work", true).await;
    let alpha = account(&client, "Alpha", true).await;
    let project = project_dir();
    git(project.path(), &["init", "-q", "-b", "main"]);
    std::fs::write(project.path().join("README.md"), "# Project\n").unwrap();
    git(project.path(), &["add", "README.md"]);
    git(project.path(), &["commit", "-q", "-m", "Start"]);
    let repo = canonical(project.path()).to_str().unwrap().to_owned();
    client
        .call::<method::FolderAdd>(cm_proto::AddFolder {
            path: repo.clone(),
            instances: vec![work.to_string(), alpha.to_string()],
            replace: false,
        })
        .await
        .unwrap();
    let runners = script_chats(
        &data,
        Duration::from_millis(400),
        Duration::from_millis(100),
    )
    .unwrap();
    time_leads(&data, Duration::from_secs(300), Duration::from_millis(100)).unwrap();
    let team = client
        .call::<method::TeamsCreate>(NewTeam {
            name: "App".into(),
            folders: vec![repo],
            with_presets: true,
        })
        .await
        .unwrap();
    for (role, member) in [("lead", work), ("coding", alpha)] {
        client
            .call::<method::TeamsSetMembers>(SetTeamMembers {
                team: team.id.clone(),
                role: role.into(),
                members: vec![TeamMemberSetting {
                    worker: TeamMemberRef::Account(member),
                    concurrency: 1,
                    model: None,
                    effort: None,
                }],
            })
            .await
            .unwrap();
    }
    let goal = client
        .call::<method::TeamsStartGoal>(StartTeamGoal {
            team: team.id.clone(),
            text: "Fix the login page".into(),
            folder: None,
        })
        .await
        .unwrap();
    let chat = goal.chat.clone().unwrap();
    assert_eq!(chat.instance, Leads::chat_instance(work));
    let lead = until("the lead's conversation starts", async || {
        runners.find(&chat)
    })
    .await;
    lead.lines(hello());
    let goals = async || -> Vec<TeamGoal> {
        client
            .call::<method::TeamsGoals>(TeamTarget {
                team: team.id.clone(),
            })
            .await
            .unwrap()
    };
    until("the goal runs", async || {
        goals()
            .await
            .into_iter()
            .find(|found| found.id == goal.id && found.state == TeamGoalState::Running)
    })
    .await;
    entered(&lead, "Fix the login page").await;
    lead.lines(answered(
        "t1",
        "Fix the login page",
        "Handing it to coding.",
    ));

    // The lead's Claude Code hands the task out through its own `team` server.
    let server = lead.lead_server().unwrap();
    let created = lead_tool(
        &data,
        work,
        &server,
        Some(&chat.session),
        "create_tasks",
        json!({"tasks": [{"title": "Fix the redirect", "role": "coding",
            "task": "Fix the redirect after sign-in; run the tests."}]}),
    )
    .await
    .unwrap()
    .unwrap();
    assert_ne!(created["isError"], true, "{created}");
    let job = until("the task is listed", async || {
        let jobs: Vec<TeamJob> =
            serde_json::from_value(rpc(&client, "team.jobs", json!(null)).await.unwrap()).unwrap();
        jobs.into_iter().find(|job| job.title == "Fix the redirect")
    })
    .await;
    let place = job.place.clone().unwrap();
    assert_eq!(place.team, team.id);
    assert_eq!(place.role.as_deref(), Some("coding"));
    assert_eq!(place.goal.as_deref(), Some(goal.id.as_str()));
    assert_eq!(
        job.conversation.as_deref(),
        Some(chat.session.as_str()),
        "its news goes to the goal"
    );
    // Who handed it out: the lead account, in its history and the team's feed.
    let history = client
        .call::<method::TeamHistory>(TeamJobTarget {
            job: job.id.clone(),
        })
        .await
        .unwrap();
    let Some(TeamHistoryEntry::Created(created)) = history.entries.first() else {
        panic!("{:?}", history.entries);
    };
    let handed_out_by = created.lead.clone().unwrap();
    assert_eq!(
        (handed_out_by.worker, handed_out_by.name.as_str()),
        (TeamMemberRef::Account(work), "Work")
    );
    let feed = client
        .call::<method::TeamsActivity>(TeamActivityQuery {
            team: team.id.clone(),
            before: None,
            limit: None,
        })
        .await
        .unwrap();
    let dispatched = feed
        .entries
        .iter()
        .find(|entry| matches!(entry.what, TeamActivityWhat::Dispatched { .. }))
        .unwrap();
    assert_eq!(
        dispatched
            .worker
            .as_ref()
            .map(|worker| worker.name.as_str()),
        Some("Work")
    );

    // Alpha, the coding member, takes it and reports.
    let mut run = workers.take_job(&job.id).await;
    let started = until("the task starts on Alpha", async || {
        let jobs: Vec<TeamJob> =
            serde_json::from_value(rpc(&client, "team.jobs", json!(null)).await.unwrap()).unwrap();
        jobs.into_iter()
            .find(|found| found.id == job.id && found.helper == Some(alpha))
    })
    .await;
    assert_eq!(started.helper_name, "Alpha");
    let session = uuid::Uuid::new_v4().to_string();
    run.start(&session);
    run.report(
        &session,
        "## Done\n\nThe redirect is fixed and the tests pass.",
    );
    run.until_ended().await;
    until("the task waits for review", async || {
        let jobs: Vec<TeamJob> =
            serde_json::from_value(rpc(&client, "team.jobs", json!(null)).await.unwrap()).unwrap();
        jobs.into_iter()
            .find(|found| found.id == job.id && found.state == TeamJobState::Review)
    })
    .await;

    // Its report goes into the goal's conversation, which is idle.
    let update = entered(&lead, "[Collaboration update]").await;
    assert!(update.contains(&format!("Task {}", job.id)), "{update}");
    assert!(
        update.contains("Alpha finished. Its report begins:"),
        "{update}"
    );
    assert!(update.contains("The redirect is fixed"), "{update}");
    drop(client);
    daemon.stop().await;
}
