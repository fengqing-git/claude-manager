//! `team.*` through the protocol: who a main account may hand tasks to, the `team.changed`
//! and `team.agents` events, registering agents on this computer, refusals, and what deleting
//! an account and resetting do to the settings. Tasks themselves need the `team` MCP server
//! inside Linux; `src/team/tests.rs`, `src/team/agents/tests.rs` and `src/mcp/team_tests.rs`
//! run them against a scripted helper and fake agent programs.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_proto::{
    AdoptTeamJob, CleanTeamJob, DeleteInstance, ErrorCode, Event, HostAgentKind, HostAgentTarget,
    InstanceTarget, NewHostAgent, RESET_CONFIRMATION, ReplyToTeamJob, ResetParams, SetTeam,
    TeamJobTarget, TeamNotified, UpdateHostAgent, method,
};
use common::{TestDaemon, create_instance, next_event};

fn target(instance: &str) -> InstanceTarget {
    InstanceTarget {
        instance: instance.into(),
    }
}

#[tokio::test]
async fn a_main_account_lists_who_it_may_hand_tasks_to() {
    let daemon = TestDaemon::start().await;
    // These tests hand out new work the old way, which the app no longer can.
    cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let main = create_instance(&client, "Main", None).await.instance.id;
    let first = create_instance(&client, "First", None).await.instance.id;
    let second = create_instance(&client, "Second", None).await.instance.id;

    let unset = client
        .call::<method::TeamGet>(target("Main"))
        .await
        .unwrap();
    assert_eq!(unset.instance, main);
    assert!(!unset.enabled);
    assert!(unset.helpers.is_empty());

    let set = client
        .call::<method::TeamSet>(SetTeam {
            instance: "claude1".into(),
            enabled: true,
            helpers: vec![second, first],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    assert!(set.enabled);
    assert_eq!(set.helpers, [second, first]);
    let Event::TeamChanged(changed) =
        next_event(&mut events, |event| matches!(event, Event::TeamChanged(_))).await
    else {
        unreachable!();
    };
    assert_eq!(changed, set);
    assert_eq!(
        client
            .call::<method::TeamGet>(target("Main"))
            .await
            .unwrap(),
        set
    );

    for helpers in [
        vec![main],
        vec![cm_model::InstanceId::generate()],
        vec![first, first],
    ] {
        let refused = client
            .call::<method::TeamSet>(SetTeam {
                instance: "Main".into(),
                enabled: true,
                helpers,
                agents: Vec::new(),
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{refused:?}");
    }
    let unknown = client
        .call::<method::TeamGet>(target("Nobody"))
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    assert!(
        client
            .call::<method::TeamJobs>(())
            .await
            .unwrap()
            .is_empty()
    );
    for call in ["pause", "resume", "cancel"] {
        let job = TeamJobTarget {
            job: "t0000".into(),
        };
        let refused = match call {
            "pause" => client.call::<method::TeamPause>(job).await,
            "resume" => client.call::<method::TeamResume>(job).await,
            _ => client.call::<method::TeamCancel>(job).await,
        }
        .unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotFound, "{call}");
    }

    let unknown = client
        .call::<method::TeamReply>(ReplyToTeamJob {
            job: "t0000".into(),
            message: "more".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
    let empty = client
        .call::<method::TeamReply>(ReplyToTeamJob {
            job: "t0000".into(),
            message: "  ".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(empty.code, ErrorCode::InvalidRequest);
    let report = client
        .call::<method::TeamReport>(TeamJobTarget {
            job: "t0000".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(report.code, ErrorCode::NotFound);
    let clean = client
        .call::<method::TeamClean>(CleanTeamJob {
            job: "t0000".into(),
            delete_branch: true,
            force: false,
        })
        .await
        .unwrap_err();
    assert_eq!(clean.code, ErrorCode::NotFound);

    // A conversation adopts only its own account's tasks; nothing waits yet; an agent's task
    // tools open only for a running task's own token.
    let adopt = client
        .call::<method::TeamAdopt>(AdoptTeamJob {
            job: "t0000".into(),
            instance: "Main".into(),
            conversation: "0b5c7d2e-2222-4a5b-9c3d-000000000009".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(adopt.code, ErrorCode::NotFound);
    let waiting = client.call::<method::TeamNotifications>(()).await.unwrap();
    assert!(waiting.is_empty());
    client
        .call::<method::TeamNotifiedMark>(TeamNotified { ids: vec![1, 2] })
        .await
        .unwrap();
    let tools = cm_client::connect_task_tools(&daemon.options(), "t0000", "k0123456789ab")
        .await
        .err()
        .expect("no such run");
    assert_eq!(tools.code, ErrorCode::InvalidRequest);

    // A deleted account leaves the lists it was on.
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: second,
            confirm: "claude3".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let after = client
        .call::<method::TeamGet>(target("Main"))
        .await
        .unwrap();
    assert_eq!(after.helpers, [first]);
    daemon.stop().await;
}

#[tokio::test]
async fn removing_all_data_clears_the_settings() {
    let daemon = TestDaemon::start().await;
    // These tests hand out new work the old way, which the app no longer can.
    cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
    let client = daemon.client().await;
    create_instance(&client, "Main", None).await;
    let helper = create_instance(&client, "Helper", None).await.instance.id;
    client
        .call::<method::TeamSet>(SetTeam {
            instance: "Main".into(),
            enabled: true,
            helpers: vec![helper],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    let main = create_instance(&client, "Main", None).await.instance;
    let settings = client
        .call::<method::TeamGet>(target(&main.id.to_string()))
        .await
        .unwrap();
    assert!(!settings.enabled);
    assert!(settings.helpers.is_empty());
    daemon.stop().await;
}

fn new_agent(name: &str, kind: HostAgentKind, program: &std::path::Path) -> NewHostAgent {
    NewHostAgent {
        name: name.into(),
        kind,
        cli: None,
        program: program.display().to_string(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
    }
}

#[tokio::test]
async fn agents_on_this_computer_are_registered_offered_and_removed() {
    use std::os::unix::fs::PermissionsExt;

    let daemon = TestDaemon::start().await;
    // These tests hand out new work the old way, which the app no longer can.
    cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let main = create_instance(&client, "Main", None).await.instance.id;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("runner");
    // A custom agent is never run to check it.
    std::fs::write(&program, "#!/bin/sh\ntouch \"$0.ran\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let plain = dir.path().join("notes.txt");
    std::fs::write(&plain, "").unwrap();

    let mut with_model = new_agent("Runner", HostAgentKind::Custom, &program);
    with_model.model = Some("fast".into());
    let mut with_args = new_agent("Codex", HostAgentKind::Codex, &program);
    with_args.args = vec!["--yolo".into()];
    let mut none_at_once = new_agent("Runner", HostAgentKind::Custom, &program);
    none_at_once.concurrency = 0;
    let mut custom_effort = new_agent("Runner", HostAgentKind::Custom, &program);
    custom_effort.effort = Some("high".into());
    let mut gemini_effort = new_agent("Gemini", HostAgentKind::Gemini, &program);
    gemini_effort.effort = Some("high".into());
    for refused in [
        new_agent(
            "Runner",
            HostAgentKind::Custom,
            std::path::Path::new("runner"),
        ),
        new_agent("Runner", HostAgentKind::Custom, &plain),
        new_agent("Runner", HostAgentKind::Custom, &dir.path().join("missing")),
        new_agent(" ", HostAgentKind::Custom, &program),
        with_model,
        with_args,
        none_at_once,
        custom_effort,
        gemini_effort,
    ] {
        let error = client
            .call::<method::TeamAddAgent>(refused.clone())
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{refused:?}");
    }

    let mut runner = new_agent("Runner", HostAgentKind::Custom, &program);
    runner.args = vec!["--fast".into(), "a b".into()];
    runner.concurrency = 2;
    let agent = client.call::<method::TeamAddAgent>(runner).await.unwrap();
    assert_eq!(agent.name, "Runner");
    assert_eq!(agent.args, ["--fast", "a b"]);
    assert_eq!(agent.concurrency, 2);
    assert_eq!((agent.version.clone(), agent.problem.clone()), (None, None));
    assert!(!dir.path().join("runner.ran").exists());
    let Event::TeamAgents(listed) =
        next_event(&mut events, |event| matches!(event, Event::TeamAgents(_))).await
    else {
        unreachable!();
    };
    assert_eq!(listed, std::slice::from_ref(&agent));
    let taken = client
        .call::<method::TeamAddAgent>(new_agent("runner", HostAgentKind::Custom, &program))
        .await
        .unwrap_err();
    assert_eq!(taken.code, ErrorCode::InvalidRequest);
    assert_eq!(
        client.call::<method::TeamAgents>(()).await.unwrap(),
        std::slice::from_ref(&agent)
    );

    let set = client
        .call::<method::TeamSet>(SetTeam {
            instance: "Main".into(),
            enabled: true,
            helpers: Vec::new(),
            agents: vec![agent.id.clone()],
        })
        .await
        .unwrap();
    assert_eq!(set.agents, std::slice::from_ref(&agent.id));
    for agents in [
        vec!["a9999".to_owned()],
        vec![agent.id.clone(), agent.id.clone()],
    ] {
        let refused = client
            .call::<method::TeamSet>(SetTeam {
                instance: "Main".into(),
                enabled: true,
                helpers: Vec::new(),
                agents,
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{refused:?}");
    }

    let updated = client
        .call::<method::TeamUpdateAgent>(UpdateHostAgent {
            agent: agent.id.clone(),
            name: "Runner 2".into(),
            program: program.display().to_string(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 40,
        })
        .await
        .unwrap();
    assert_eq!(
        (updated.name.as_str(), updated.concurrency),
        ("Runner 2", 40),
        "no upper limit"
    );
    assert_eq!(updated.kind, HostAgentKind::Custom);
    std::fs::remove_file(&program).unwrap();
    let checked = client
        .call::<method::TeamCheckAgent>(HostAgentTarget {
            agent: agent.id.clone(),
        })
        .await
        .unwrap();
    // In the language the app shows.
    assert!(checked.problem.is_some(), "{checked:?}");

    client
        .call::<method::TeamRemoveAgent>(HostAgentTarget {
            agent: agent.id.clone(),
        })
        .await
        .unwrap();
    let Event::TeamChanged(changed) = next_event(
        &mut events,
        |event| matches!(event, Event::TeamChanged(settings) if settings.agents.is_empty()),
    )
    .await
    else {
        unreachable!();
    };
    assert_eq!(changed.instance, main);
    let gone = client
        .call::<method::TeamRemoveAgent>(HostAgentTarget { agent: agent.id })
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);

    std::fs::write(&program, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    client
        .call::<method::TeamAddAgent>(new_agent("Again", HostAgentKind::Custom, &program))
        .await
        .unwrap();
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::TeamAgents>(())
            .await
            .unwrap()
            .is_empty()
    );
    daemon.stop().await;
}

/// Work orders through the protocol with the factory off, so nothing needs a Linux: numbers,
/// priorities, dependencies, why tasks wait, moving, changing, history and the refusals.
#[tokio::test]
async fn work_orders_queue_through_the_protocol() {
    use cm_proto::{
        AcceptTeamTask, CreateTeamTasks, MoveTeamTask, SendBackTeamTask, SetTeamFactory,
        TeamHistoryEntry, TeamJobState, TeamNewTask, TeamPriority, TeamWaitReason, TeamWatching,
        UpdateTeamTask,
    };

    let daemon = TestDaemon::start().await;
    // These tests hand out new work the old way, which the app no longer can.
    cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
    let client = daemon.client().await;
    let main = create_instance(&client, "Main", None).await.instance.id;
    let lucky = create_instance(&client, "Lucky", None).await.instance.id;
    let project = common::project_dir();
    std::fs::create_dir_all(project.path().join(".git")).unwrap();
    client
        .call::<method::FolderAdd>(cm_proto::AddFolder {
            path: project.path().to_str().unwrap().into(),
            instances: vec![main.to_string(), lucky.to_string()],
            replace: false,
        })
        .await
        .unwrap();
    client
        .call::<method::TeamSet>(SetTeam {
            instance: "Main".into(),
            enabled: true,
            helpers: vec![lucky],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    let paused = client
        .call::<method::TeamSetFactory>(SetTeamFactory {
            instance: "Main".into(),
            running: false,
        })
        .await
        .unwrap();
    assert!(!paused.factory_running);
    let set_again = client
        .call::<method::TeamSet>(SetTeam {
            instance: "Main".into(),
            enabled: true,
            helpers: vec![lucky],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    assert!(
        !set_again.factory_running,
        "team.set leaves the switch alone"
    );

    let task = |title: &str, priority: TeamPriority, depends_on: &[&str]| TeamNewTask {
        title: title.into(),
        task: format!("Do {title}"),
        criteria: Some("Tests pass".into()),
        priority: Some(priority),
        risk: None,
        eligibility: None,
        depends_on: depends_on.iter().map(|id| (*id).to_owned()).collect(),
        base: None,
        model: None,
        effort: None,
        timeout_minutes: None,
        role: None,
        work: None,
    };
    let folder = common::canonical(project.path());
    let created = client
        .call::<method::TeamCreate>(CreateTeamTasks {
            instance: "Main".into(),
            folder: folder.to_str().unwrap().into(),
            tasks: vec![
                task("one", TeamPriority::Low, &[]),
                task("two", TeamPriority::Urgent, &["#1"]),
                task("three", TeamPriority::Low, &[]),
            ],
        })
        .await
        .unwrap();
    let numbers: Vec<u32> = created.iter().map(|job| job.number).collect();
    assert_eq!(numbers, [1, 2, 3]);
    assert!(created.iter().all(|job| job.state == TeamJobState::Queued));
    assert_eq!(created[1].depends_on, [created[0].id.clone()]);
    let reason = |job: &cm_proto::TeamJob| job.waiting.as_ref().map(|waiting| waiting.reason);
    assert_eq!(reason(&created[0]), Some(TeamWaitReason::FactoryPaused));
    assert_eq!(reason(&created[1]), Some(TeamWaitReason::Dependencies));

    let moved = client
        .call::<method::TeamMove>(MoveTeamTask {
            job: created[2].id.clone(),
            priority: None,
            before: Some(format!("T-{:04}", created[0].number)),
        })
        .await
        .unwrap();
    assert!(moved.rank < created[0].rank);
    let changed = client
        .call::<method::TeamUpdate>(UpdateTeamTask {
            job: created[0].id.clone(),
            title: Some("One, renamed".into()),
            task: None,
            criteria: Some(String::new()),
            priority: Some(TeamPriority::High),
            eligibility: None,
            depends_on: None,
            risk: Some(cm_proto::TeamRisk::High),
            folder: None,
            role: None,
            work: None,
        })
        .await
        .unwrap();
    assert_eq!(
        (changed.title.as_str(), changed.priority, changed.risk),
        ("One, renamed", TeamPriority::High, cm_proto::TeamRisk::High)
    );
    let cycle = client
        .call::<method::TeamUpdate>(UpdateTeamTask {
            job: created[0].id.clone(),
            title: None,
            task: None,
            criteria: None,
            priority: None,
            eligibility: None,
            depends_on: Some(vec![created[1].id.clone()]),
            risk: None,
            folder: None,
            role: None,
            work: None,
        })
        .await
        .unwrap_err();
    assert_eq!(cycle.code, ErrorCode::InvalidRequest);

    let history = client
        .call::<method::TeamHistory>(TeamJobTarget {
            job: created[0].id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(history.task, "Do one");
    assert_eq!(history.criteria, None, "cleared");
    assert!(matches!(
        history.entries.as_slice(),
        [TeamHistoryEntry::Created(_)]
    ));
    let not_yet = client
        .call::<method::TeamAccept>(AcceptTeamTask {
            job: created[0].id.clone(),
            note: None,
        })
        .await
        .unwrap_err();
    assert_eq!(not_yet.code, ErrorCode::InvalidRequest);
    let not_back = client
        .call::<method::TeamSendBack>(SendBackTeamTask {
            job: created[0].id.clone(),
            feedback: "More".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(not_back.code, ErrorCode::InvalidRequest);
    client
        .call::<method::TeamWatchingSet>(TeamWatching {
            viewer: "window-1".into(),
            conversations: vec!["5f0c7d2e-1111".into()],
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::TeamAcceptances>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        client
            .call::<method::TeamRests>(())
            .await
            .unwrap()
            .is_empty(),
        "nobody rests yet"
    );
    // Ending a rest that is not there changes nothing; a worker must be named, once.
    let rests = client
        .call::<method::TeamEndRest>(cm_proto::EndTeamRest {
            helper: Some(lucky),
            agent: None,
        })
        .await
        .unwrap();
    assert!(rests.is_empty(), "{rests:?}");
    for (helper, agent, code) in [
        (None, None, ErrorCode::InvalidRequest),
        (
            Some(lucky),
            Some("a0001".to_owned()),
            ErrorCode::InvalidRequest,
        ),
        (None, Some("agone".to_owned()), ErrorCode::NotFound),
    ] {
        let refused = client
            .call::<method::TeamEndRest>(cm_proto::EndTeamRest { helper, agent })
            .await
            .unwrap_err();
        assert_eq!(refused.code, code, "{refused:?}");
    }
    let jobs = client.call::<method::TeamJobs>(()).await.unwrap();
    assert_eq!(jobs.len(), 3);
    assert!(
        jobs.iter()
            .all(|job| job.folder == folder.to_str().unwrap())
    );
}

#[tokio::test]
async fn projects_review_policy_and_risk_are_set_through_the_protocol() {
    use cm_proto::{
        CreateTeamTasks, InstanceTarget, SetTeamProject, SetTeamReviewPolicy, SetTeamRisk,
        TeamNewTask, TeamProjectsQuery, TeamRisk,
    };

    let daemon = TestDaemon::start().await;
    // These tests hand out new work the old way, which the app no longer can.
    cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
    let client = daemon.client().await;
    let main = create_instance(&client, "Main", None).await.instance.id;
    let lucky = create_instance(&client, "Lucky", None).await.instance.id;
    let project = common::project_dir();
    std::fs::create_dir_all(project.path().join(".git")).unwrap();
    std::fs::create_dir_all(project.path().join("src")).unwrap();
    client
        .call::<method::FolderAdd>(cm_proto::AddFolder {
            path: project.path().to_str().unwrap().into(),
            instances: vec![main.to_string(), lucky.to_string()],
            replace: false,
        })
        .await
        .unwrap();
    let repository = project.path().canonicalize().unwrap();

    let set = client
        .call::<method::TeamSetProject>(SetTeamProject {
            instance: "Main".into(),
            folder: repository.join("src").to_str().unwrap().into(),
            check_command: Some("  just test  ".into()),
            check_timeout_minutes: Some(20),
        })
        .await
        .unwrap();
    assert_eq!(
        set.folder,
        repository.display().to_string(),
        "its repository"
    );
    assert_eq!(set.check_command.as_deref(), Some("just test"));
    assert_eq!(set.check_timeout_minutes, 20);
    let refused = client
        .call::<method::TeamSetProject>(SetTeamProject {
            instance: "Main".into(),
            folder: std::env::temp_dir().to_str().unwrap().into(),
            check_command: Some("true".into()),
            check_timeout_minutes: None,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::InvalidRequest);
    let cleared = client
        .call::<method::TeamSetProject>(SetTeamProject {
            instance: "Main".into(),
            folder: repository.to_str().unwrap().into(),
            check_command: Some(String::new()),
            check_timeout_minutes: None,
        })
        .await
        .unwrap();
    assert_eq!(cleared.check_command, None);
    assert_eq!(cleared.check_timeout_minutes, 20);
    let listed = client
        .call::<method::TeamProjects>(TeamProjectsQuery {
            instance: "Main".into(),
        })
        .await
        .unwrap();
    assert_eq!(listed, [cleared]);

    let policy = client
        .call::<method::TeamReviewPolicyGet>(InstanceTarget {
            instance: "Main".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        (
            policy.check_rounds,
            policy.digest_minutes,
            policy.digest_tasks
        ),
        (3, 30, 5)
    );
    let changed = client
        .call::<method::TeamSetReviewPolicy>(SetTeamReviewPolicy {
            instance: "Main".into(),
            check_rounds: Some(5),
            digest_minutes: Some(0),
            digest_tasks: None,
        })
        .await
        .unwrap();
    assert_eq!(
        (
            changed.check_rounds,
            changed.digest_minutes,
            changed.digest_tasks
        ),
        (5, 0, 5)
    );
    let out_of_range = client
        .call::<method::TeamSetReviewPolicy>(SetTeamReviewPolicy {
            instance: "Main".into(),
            check_rounds: Some(0),
            digest_minutes: None,
            digest_tasks: None,
        })
        .await
        .unwrap_err();
    assert_eq!(out_of_range.code, cm_proto::ErrorCode::InvalidRequest);

    client
        .call::<method::TeamSet>(SetTeam {
            instance: "Main".into(),
            enabled: true,
            helpers: vec![lucky],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    let created = client
        .call::<method::TeamCreate>(CreateTeamTasks {
            instance: "Main".into(),
            folder: repository.to_str().unwrap().into(),
            tasks: vec![TeamNewTask {
                title: "Risky".into(),
                task: "Do it".into(),
                criteria: None,
                priority: None,
                risk: Some(TeamRisk::High),
                eligibility: None,
                depends_on: Vec::new(),
                base: None,
                model: None,
                effort: None,
                timeout_minutes: None,
                role: None,
                work: None,
            }],
        })
        .await
        .unwrap();
    assert_eq!(created[0].risk, TeamRisk::High);
    let lowered = client
        .call::<method::TeamSetRisk>(SetTeamRisk {
            job: created[0].id.clone(),
            risk: TeamRisk::Normal,
        })
        .await
        .unwrap();
    assert_eq!(lowered.risk, TeamRisk::Normal);
}
