use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};

use super::*;
use crate::{HostAgentRecord, NewInstanceRecord};

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: crate::fixture_hardware(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

pub(crate) fn job(
    id: &str,
    leader: InstanceId,
    helper: InstanceId,
    state: &str,
    at: i64,
) -> TeamJobRecord {
    TeamJobRecord {
        id: id.into(),
        leader,
        helper: Some(helper),
        agent: None,
        helper_name: "Helper".into(),
        title: "Fix the tests".into(),
        state: state.into(),
        branch: format!("cm/lucky/{id}"),
        worktree: format!("/repo/.claude/worktrees/cm-lucky-{id}"),
        base: "0123abcd".into(),
        session_id: None,
        model: None,
        effort: None,
        summary: None,
        note: None,
        changed_files: None,
        timeout_minutes: 60,
        worked_seconds: 0,
        outcome: None,
        pending_message: None,
        task: None,
        cleaned: false,
        run_started_at: None,
        run_ended_at: None,
        created_at: Timestamp::from_millisecond(at).unwrap(),
        updated_at: Timestamp::from_millisecond(at).unwrap(),
        parent_conversation: None,
        parent_desktop: false,
        number: u32::try_from(at).unwrap() + 1,
        priority: "normal".into(),
        rank: at * 1024,
        eligibility: "{}".into(),
        depends_on: "[]".into(),
        folder: "/repo".into(),
        origin_cwd: None,
        base_ref: None,
        spec: None,
        criteria: None,
        round: 0,
        avoid_worker: None,
        team: None,
        role: None,
        goal: None,
        is_legacy: false,
        handovers: 0,
        avoid_cause: None,
        failed_members: None,
        asked_model: None,
        asked_effort: None,
    }
}

#[test]
fn settings_start_off_and_keep_the_order_of_helpers() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    let unset = store.team_settings(main).unwrap();
    assert!(!unset.enabled);
    assert!(unset.helpers.is_empty());

    let settings = TeamSettingsRecord {
        instance: main,
        enabled: true,
        helpers: vec![second, first],
        agents: Vec::new(),
        factory_running: true,
    };
    store.set_team_settings(&settings).unwrap();
    assert_eq!(store.team_settings(main).unwrap(), settings);

    let fewer = TeamSettingsRecord {
        instance: main,
        enabled: false,
        helpers: vec![first],
        agents: Vec::new(),
        factory_running: true,
    };
    store.set_team_settings(&fewer).unwrap();
    assert_eq!(store.team_settings(main).unwrap(), fewer);
}

#[test]
fn refuses_unknown_accounts_and_an_account_listing_itself() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let unknown = TeamSettingsRecord {
        instance: main,
        enabled: true,
        helpers: vec![InstanceId::generate()],
        agents: Vec::new(),
        factory_running: true,
    };
    assert!(matches!(
        store.set_team_settings(&unknown),
        Err(StoreError::NotFound { .. })
    ));
    let itself = TeamSettingsRecord {
        instance: main,
        enabled: true,
        helpers: vec![main],
        agents: Vec::new(),
        factory_running: true,
    };
    assert!(store.set_team_settings(&itself).is_err());
    assert!(!store.team_settings(main).unwrap().enabled);
}

#[test]
fn deleting_an_account_removes_its_settings_listings_and_tasks() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let helper = account(&mut store, "Helper");
    let other = account(&mut store, "Other");
    store
        .set_team_settings(&TeamSettingsRecord {
            instance: main,
            enabled: true,
            helpers: vec![helper, other],
            agents: Vec::new(),
            factory_running: true,
        })
        .unwrap();
    store
        .save_team_job(&job("t0001", main, helper, "working", 1))
        .unwrap();
    store
        .save_team_job(&job("t0002", main, other, "done", 2))
        .unwrap();

    store.delete_instance(helper, false).unwrap();
    assert_eq!(store.team_settings(main).unwrap().helpers, [other]);
    let left: Vec<String> = store
        .list_team_jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(left, ["t0002"]);

    store.delete_instance(main, false).unwrap();
    assert!(store.list_team_jobs().unwrap().is_empty());
    assert!(store.team_settings(main).unwrap().helpers.is_empty());
}

#[test]
fn saves_tasks_whole_and_lists_the_newest_first() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let helper = account(&mut store, "Helper");
    let mut first = job("t0001", main, helper, "working", 1);
    store.save_team_job(&first).unwrap();
    store
        .save_team_job(&job("t0002", main, helper, "starting", 2))
        .unwrap();
    first.state = "done".into();
    first.session_id = Some("4f1c".into());
    first.changed_files = Some(3);
    first.worked_seconds = 90;
    first.outcome = Some("{}".into());
    first.run_started_at = Some(Timestamp::from_millisecond(5).unwrap());
    first.run_ended_at = Some(Timestamp::from_millisecond(9).unwrap());
    first.parent_conversation = Some("0b5c7d2e-2222-4a5b-9c3d-00000000000b".into());
    first.parent_desktop = true;
    store.save_team_job(&first).unwrap();
    let jobs = store.list_team_jobs().unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].id, "t0002");
    assert_eq!(jobs[1], first);
    assert!(
        store
            .save_team_job(&job("t0003", main, InstanceId::generate(), "done", 3))
            .is_err()
    );
}

#[test]
fn pruning_keeps_the_newest_finished_tasks_and_every_unfinished_one() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let other = account(&mut store, "Other");
    let helper = account(&mut store, "Helper");
    for n in 0..5 {
        store
            .save_team_job(&job(&format!("t000{n}"), main, helper, "done", n))
            .unwrap();
    }
    store
        .save_team_job(&job("tp000", main, helper, "paused", 0))
        .unwrap();
    store
        .save_team_job(&job("to000", other, helper, "failed", 0))
        .unwrap();
    let mut removed = store.prune_team_jobs(main, 2).unwrap();
    removed.sort();
    assert_eq!(removed, ["t0000", "t0001", "t0002"]);
    let mut left: Vec<String> = store
        .list_team_jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    left.sort();
    assert_eq!(left, ["t0003", "t0004", "to000", "tp000"]);
}

#[test]
fn deleting_a_task_removes_only_its_row() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let helper = account(&mut store, "Helper");
    store
        .save_team_job(&job("t0001", main, helper, "done", 1))
        .unwrap();
    store
        .save_team_job(&job("t0002", main, helper, "working", 2))
        .unwrap();
    assert!(store.delete_team_job("t0001").unwrap());
    assert!(!store.delete_team_job("t0001").unwrap(), "gone already");
    let left: Vec<String> = store
        .list_team_jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(left, ["t0002"]);
}

fn agent(store: &mut Store, id: &str, name: &str) {
    store
        .add_host_agent(&HostAgentRecord {
            id: id.into(),
            name: name.into(),
            kind: "codex".into(),
            cli: None,
            program: "/usr/local/bin/codex".into(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
            version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
}

#[test]
fn main_accounts_list_agents_in_order_and_lose_removed_ones() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    let other = account(&mut store, "Other");
    agent(&mut store, "a0001", "Codex");
    agent(&mut store, "a0002", "Codex fast");
    for instance in [main, other] {
        store
            .set_team_settings(&TeamSettingsRecord {
                instance,
                enabled: true,
                helpers: Vec::new(),
                agents: vec!["a0002".into(), "a0001".into()],
                factory_running: true,
            })
            .unwrap();
    }
    assert_eq!(
        store.team_settings(main).unwrap().agents,
        ["a0002", "a0001"]
    );
    let unknown = TeamSettingsRecord {
        instance: main,
        enabled: true,
        helpers: Vec::new(),
        agents: vec!["a9999".into()],
        factory_running: true,
    };
    assert!(matches!(
        store.set_team_settings(&unknown),
        Err(StoreError::NotFound { what: "agent", .. })
    ));

    let mut leaders = store.remove_host_agent("a0002").unwrap();
    leaders.sort();
    let mut expected = vec![main, other];
    expected.sort();
    assert_eq!(leaders, expected);
    assert_eq!(store.team_settings(main).unwrap().agents, ["a0001"]);
    assert_eq!(store.team_settings(other).unwrap().agents, ["a0001"]);

    store.delete_instance(main, false).unwrap();
    assert!(store.team_settings(main).unwrap().agents.is_empty());
    assert_eq!(
        store.list_host_agents().unwrap().len(),
        1,
        "agents outlive accounts"
    );
}

#[test]
fn agent_tasks_have_no_helper_account_and_outlive_their_agent() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    agent(&mut store, "a0001", "Codex");
    let mut task = job("t0001", main, main, "done", 1);
    task.helper = None;
    task.agent = Some("a0001".into());
    task.helper_name = "Codex".into();
    task.task = Some("Fix it".into());
    store.save_team_job(&task).unwrap();
    store.remove_host_agent("a0001").unwrap();
    assert_eq!(store.list_team_jobs().unwrap(), [task.clone()]);
    assert_eq!(store.host_agent_ids_in_use().unwrap(), ["a0001"]);

    let mut both = task.clone();
    both.id = "t0002".into();
    both.helper = Some(main);
    assert!(
        store.save_team_job(&both).is_err(),
        "a helper or an agent, not both"
    );
    let mut neither = task;
    neither.id = "t0003".into();
    neither.agent = None;
    neither.state = "queued".into();
    store.save_team_job(&neither).unwrap();
    assert!(
        store.list_team_jobs().unwrap().contains(&neither),
        "a task that waits for its first start has no worker yet"
    );
}

#[test]
fn a_reset_removes_every_agent() {
    let mut store = Store::open_in_memory().unwrap();
    agent(&mut store, "a0001", "Codex");
    store.erase(&[], &[]).unwrap();
    assert!(store.list_host_agents().unwrap().is_empty());
}

#[test]
fn an_accounts_model_list_is_kept_and_goes_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    assert_eq!(store.account_models(main).unwrap(), None);
    let at = Timestamp::from_millisecond(7).unwrap();
    store.set_account_models(main, "[]", at).unwrap();
    store
        .set_account_models(main, r#"[{"id":"opus"}]"#, at)
        .unwrap();
    assert_eq!(
        store.account_models(main).unwrap(),
        Some((r#"[{"id":"opus"}]"#.to_owned(), at))
    );
    assert!(
        store
            .set_account_models(InstanceId::generate(), "[]", at)
            .is_err()
    );
    store.delete_instance(main, false).unwrap();
    assert_eq!(store.account_models(main).unwrap(), None);
}
