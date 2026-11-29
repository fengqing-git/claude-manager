use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};
use pretty_assertions::assert_eq;

use super::*;
use crate::{
    HostAgentRecord, NewInstanceRecord, TeamActivityRecord, TeamGoalRecord, TeamHandoffRecord,
};

pub(crate) fn account(store: &mut Store, name: &str) -> InstanceId {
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

pub(crate) fn agent(store: &mut Store, id: &str, name: &str) {
    store
        .add_host_agent(&HostAgentRecord {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: "codex".to_owned(),
            cli: None,
            program: "/usr/local/bin/codex".to_owned(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 2,
            version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
}

pub(crate) fn at(millis: i64) -> Timestamp {
    Timestamp::from_millisecond(millis).unwrap()
}

pub(crate) fn role(id: &str, members: Vec<TeamMemberRecord>) -> TeamRoleRecord {
    TeamRoleRecord {
        id: id.to_owned(),
        preset: crate::PRESET_AVATARS
            .iter()
            .any(|(preset, _)| *preset == id)
            .then(|| id.to_owned()),
        name: None,
        duty: None,
        avatar: r#"{"kind":"text","text":"監","color":"amber"}"#.to_owned(),
        model: None,
        effort: None,
        five_hour_switches: None,
        failures_switch: None,
        kinds: None,
        members,
    }
}

pub(crate) fn member(worker: TeamWorkerRecord, concurrency: u32) -> TeamMemberRecord {
    TeamMemberRecord {
        worker,
        name: String::new(),
        concurrency,
        model: None,
        effort: None,
    }
}

pub(crate) fn team(id: &str, roles: Vec<TeamRoleRecord>) -> TeamRecord {
    TeamRecord {
        id: id.to_owned(),
        name: Some(format!("Team {id}")),
        from_account: None,
        folders: vec!["/Users/a/repo".to_owned()],
        five_hour_switches: false,
        failures_switch: true,
        failures_before_switch: 3,
        factory_running: true,
        roles,
        dispatch: TeamDispatchRecord::default(),
        created_at: at(1),
        updated_at: at(1),
    }
}

fn concurrency_of(store: &Store, team: &str, role: &str, worker: &TeamWorkerRecord) -> u32 {
    store
        .team(team)
        .unwrap()
        .unwrap()
        .roles
        .into_iter()
        .find(|found| found.id == role)
        .unwrap()
        .members
        .into_iter()
        .find(|found| &found.worker == worker)
        .unwrap()
        .concurrency
}

/// One account in two roles of one team and one role of another: each assignment keeps its own
/// concurrency, and members come back in order with their names.
#[test]
fn each_assignment_keeps_its_own_concurrency() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let personal = account(&mut store, "Personal");
    agent(&mut store, "a7k2", "Codex");
    let worker = TeamWorkerRecord::Account(work);
    store
        .create_team(&team(
            "gaaaaa",
            vec![
                role("lead", vec![member(TeamWorkerRecord::Account(personal), 1)]),
                role(
                    "coding",
                    vec![
                        member(worker.clone(), 3),
                        member(TeamWorkerRecord::Agent("a7k2".to_owned()), 2),
                    ],
                ),
                role("operations", vec![member(worker.clone(), 1)]),
            ],
        ))
        .unwrap();
    let mut second = team(
        "gbbbbb",
        vec![
            role("lead", vec![]),
            role("testing", vec![member(worker.clone(), 7)]),
        ],
    );
    second.created_at = at(2);
    store.create_team(&second).unwrap();

    assert_eq!(concurrency_of(&store, "gaaaaa", "coding", &worker), 3);
    assert_eq!(concurrency_of(&store, "gaaaaa", "operations", &worker), 1);
    assert_eq!(concurrency_of(&store, "gbbbbb", "testing", &worker), 7);
    let teams = store.list_teams().unwrap();
    assert_eq!(
        teams
            .iter()
            .map(|team| team.id.as_str())
            .collect::<Vec<_>>(),
        ["gaaaaa", "gbbbbb"]
    );
    let coding: Vec<(String, u32)> = teams[0].roles[1]
        .members
        .iter()
        .map(|member| (member.name.clone(), member.concurrency))
        .collect();
    assert_eq!(coding, [("Work".to_owned(), 3), ("Codex".to_owned(), 2)]);
    assert_eq!(teams[0].folders, ["/Users/a/repo"]);

    // Changed in one place, the others stay.
    let mut changed = store.team("gaaaaa").unwrap().unwrap();
    changed.roles[1].members[0].concurrency = 4;
    changed.roles[1].members.reverse();
    store.save_team(&changed).unwrap();
    assert_eq!(concurrency_of(&store, "gaaaaa", "coding", &worker), 4);
    assert_eq!(concurrency_of(&store, "gaaaaa", "operations", &worker), 1);
    assert_eq!(concurrency_of(&store, "gbbbbb", "testing", &worker), 7);
    let order: Vec<TeamWorkerRecord> = store.team("gaaaaa").unwrap().unwrap().roles[1]
        .members
        .iter()
        .map(|member| member.worker.clone())
        .collect();
    assert_eq!(
        order,
        [TeamWorkerRecord::Agent("a7k2".to_owned()), worker.clone()]
    );
}

/// The same account on one model in one role and another in a second, an agent with its own,
/// and a member that follows its role: each assignment keeps what it was given.
#[test]
fn each_assignment_keeps_its_own_model_and_effort() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    agent(&mut store, "a7k2", "Codex");
    let worker = TeamWorkerRecord::Account(work);
    let chosen =
        |worker: TeamWorkerRecord, model: Option<&str>, effort: Option<&str>| TeamMemberRecord {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            ..member(worker, 1)
        };
    store
        .create_team(&team(
            "gaaaaa",
            vec![
                role(
                    "lead",
                    vec![chosen(worker.clone(), Some("opus"), Some("max"))],
                ),
                role(
                    "coding",
                    vec![
                        chosen(worker.clone(), Some("sonnet"), None),
                        chosen(
                            TeamWorkerRecord::Agent("a7k2".to_owned()),
                            Some("gpt-a"),
                            Some("low"),
                        ),
                    ],
                ),
                role("docs", vec![member(worker.clone(), 1)]),
            ],
        ))
        .unwrap();
    let kept = |team: &TeamRecord| -> Vec<(String, Option<String>, Option<String>)> {
        team.roles
            .iter()
            .flat_map(|role| {
                role.members.iter().map(|member| {
                    (
                        format!("{}/{}", role.id, member.name),
                        member.model.clone(),
                        member.effort.clone(),
                    )
                })
            })
            .collect()
    };
    let read = store.team("gaaaaa").unwrap().unwrap();
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        kept(&read),
        [
            ("lead/Work".to_owned(), some("opus"), some("max")),
            ("coding/Work".to_owned(), some("sonnet"), None),
            ("coding/Codex".to_owned(), some("gpt-a"), some("low")),
            ("docs/Work".to_owned(), None, None),
        ]
    );
    let mut changed = read;
    changed.roles[1].members[0].model = None;
    changed.roles[1].members.reverse();
    store.save_team(&changed).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(read.roles[1].members[0].model.as_deref(), Some("gpt-a"));
    assert_eq!(read.roles[1].members[1].model, None, "back to its role's");
    assert_eq!(read.roles[0].members[0].model.as_deref(), Some("opus"));
    let too_long = TeamRecord {
        roles: vec![role(
            "lead",
            vec![chosen(worker, Some(&"m".repeat(129)), None)],
        )],
        ..read
    };
    assert!(store.save_team(&too_long).is_err(), "the schema bounds it");
}

#[test]
fn a_task_keeps_what_it_asked_for_apart_from_what_it_ran_on() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let record = crate::TeamJobRecord {
        model: Some("claude-opus-5-5".to_owned()),
        effort: Some("high".to_owned()),
        asked_model: Some("opus".to_owned()),
        asked_effort: None,
        ..crate::team::tests::job("t0001", work, work, "working", 5)
    };
    store.save_team_job(&record).unwrap();
    assert_eq!(store.list_team_jobs().unwrap(), [record]);
}

#[test]
fn a_worker_is_in_a_role_at_most_once_and_must_exist() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let twice = team(
        "gaaaaa",
        vec![role(
            "lead",
            vec![
                member(TeamWorkerRecord::Account(work), 1),
                member(TeamWorkerRecord::Account(work), 2),
            ],
        )],
    );
    assert!(store.create_team(&twice).is_err());
    assert!(store.team("gaaaaa").unwrap().is_none(), "nothing was kept");
    let missing = team(
        "gaaaaa",
        vec![role(
            "lead",
            vec![member(TeamWorkerRecord::Agent("zzzz".to_owned()), 1)],
        )],
    );
    assert!(matches!(
        store.create_team(&missing),
        Err(StoreError::NotFound { what: "agent", .. })
    ));
    let too_many = team(
        "gaaaaa",
        vec![role(
            "lead",
            vec![member(TeamWorkerRecord::Account(work), 1025)],
        )],
    );
    assert!(store.create_team(&too_many).is_err());
}

#[test]
fn roles_left_out_go_with_their_members_and_order_follows_the_list() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let mut saved = team(
        "gaaaaa",
        vec![
            role("lead", vec![]),
            role("coding", vec![member(TeamWorkerRecord::Account(work), 2)]),
            role("testing", vec![]),
        ],
    );
    store.create_team(&saved).unwrap();
    saved.roles.remove(1);
    let mut custom = role("rab12c", vec![member(TeamWorkerRecord::Account(work), 1)]);
    custom.name = Some("資安審查".to_owned());
    custom.duty = Some("Look for security problems.".to_owned());
    saved.roles.insert(1, custom);
    saved.updated_at = at(5);
    store.save_team(&saved).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    let ids: Vec<&str> = read.roles.iter().map(|role| role.id.as_str()).collect();
    assert_eq!(ids, ["lead", "rab12c", "testing"]);
    assert_eq!(read.updated_at, at(5));
    assert_eq!(read.created_at, at(1));
    let count: u32 = store
        .conn
        .query_row("SELECT count(*) FROM team_members", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
    let mut unnamed = role("rzzzzz", vec![]);
    unnamed.preset = None;
    saved.roles.push(unnamed);
    assert!(
        store.save_team(&saved).is_err(),
        "a custom role needs a name and duty"
    );
    assert!(matches!(
        store.save_team(&team("gnopee", vec![])),
        Err(StoreError::NotFound { what: "team", .. })
    ));
}

#[test]
fn memory_changes_only_at_its_revision() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    let empty = store.team_memory("gaaaaa").unwrap();
    assert_eq!(
        (empty.text.as_str(), empty.revision, empty.updated_by),
        ("", 0, None)
    );
    let first = store
        .set_team_memory("gaaaaa", "Use pnpm.", 0, "user", at(10))
        .unwrap()
        .unwrap();
    assert_eq!(first.revision, 1);
    assert_eq!(
        store
            .set_team_memory("gaaaaa", "stale", 0, "lead", at(11))
            .unwrap(),
        None
    );
    let second = store
        .set_team_memory("gaaaaa", "Use pnpm.\nNo force pushes.", 1, "lead", at(12))
        .unwrap()
        .unwrap();
    assert_eq!(store.team_memory("gaaaaa").unwrap(), second);
    assert_eq!(second.updated_by.as_deref(), Some("lead"));
    assert!(
        store
            .set_team_memory("gaaaaa", &"x".repeat(32 * 1024 + 1), 2, "user", at(13))
            .is_err()
    );
    assert!(matches!(
        store.team_memory("gnopee"),
        Err(StoreError::NotFound { what: "team", .. })
    ));
}

#[test]
fn deleting_a_team_takes_its_tasks_and_what_they_keep() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    store
        .create_team(&team("gbbbbb", vec![role("lead", vec![])]))
        .unwrap();
    for (id, team) in [("t0001", "gaaaaa"), ("t0002", "gbbbbb")] {
        store
            .conn
            .execute(
                "INSERT INTO team_jobs (id, leader_id, title, state, timeout_minutes, \
                 created_at, updated_at, number, rank, team_id, role_id) \
                 VALUES (?1, ?2, 'T', 'queued', 240, 0, 0, 1, 0, ?3, 'coding')",
                rusqlite::params![id, work.to_string(), team],
            )
            .unwrap();
        store
            .save_team_handoff(&TeamHandoffRecord {
                job: id.to_owned(),
                body: "{}".to_owned(),
                revision: 1,
                updated_at: at(3),
            })
            .unwrap();
    }
    store
        .save_team_goal(&TeamGoalRecord {
            id: "oaaaaa".to_owned(),
            team: "gaaaaa".to_owned(),
            title: "Ship it".to_owned(),
            folder: "/Users/a/repo".to_owned(),
            session: None,
            lead: Some(work),
            state: "idle".to_owned(),
            is_archived: false,
            lead_changes: "[]".to_owned(),
            created_at: at(1),
            updated_at: at(1),
        })
        .unwrap();
    store
        .set_team_memory("gaaaaa", "notes", 0, "user", at(1))
        .unwrap();
    assert_eq!(
        store.delete_team("gaaaaa").unwrap(),
        Some(vec!["t0001".to_owned()])
    );
    assert_eq!(store.delete_team("gaaaaa").unwrap(), None);
    assert!(store.team_handoff("t0001").unwrap().is_none());
    assert!(store.team_handoff("t0002").unwrap().is_some());
    assert!(store.team_goal("oaaaaa").unwrap().is_none());
    let jobs: Vec<String> = store
        .list_team_jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(jobs, ["t0002"]);
    assert!(store.delete_team_job("t0002").unwrap());
    assert!(
        store.team_handoff("t0002").unwrap().is_none(),
        "a pack goes with its task"
    );
}

#[test]
fn team_tasks_keep_their_place_and_outlive_their_leader() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let lucky = account(&mut store, "Lucky");
    store
        .create_team(&team(
            "gaaaaa",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    let record = crate::TeamJobRecord {
        team: Some("gaaaaa".to_owned()),
        role: Some("coding".to_owned()),
        goal: Some("oaaaaa".to_owned()),
        handovers: 2,
        avoid_cause: None,
        failed_members: None,
        ..crate::team::tests::job("t0001", work, lucky, "working", 5)
    };
    store.save_team_job(&record).unwrap();
    assert_eq!(
        store.list_team_jobs().unwrap(),
        std::slice::from_ref(&record)
    );
    store.delete_instance(work, false).unwrap();
    store.delete_instance(lucky, false).unwrap();
    let kept = store.list_team_jobs().unwrap();
    assert_eq!(
        kept,
        std::slice::from_ref(&record),
        "a team task is the team's"
    );
    let finished = crate::TeamJobRecord {
        state: "done".to_owned(),
        ..record
    };
    store.save_team_job(&finished).unwrap();
    assert!(
        store
            .save_team_job(&crate::team::tests::job("t0002", work, work, "queued", 1))
            .is_err(),
        "a new task's accounts must exist"
    );
}

#[test]
fn pruning_keeps_team_tasks_apart_from_their_accounts_old_ones() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let lucky = account(&mut store, "Lucky");
    store
        .create_team(&team(
            "gaaaaa",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    let of_team = |id: &str, state: &str, at: i64, is_legacy: bool| crate::TeamJobRecord {
        team: Some("gaaaaa".to_owned()),
        role: (!is_legacy).then(|| "coding".to_owned()),
        is_legacy,
        ..crate::team::tests::job(id, work, lucky, state, at)
    };
    for n in 0..4 {
        store
            .save_team_job(&of_team(&format!("tt00{n}"), "done", n, false))
            .unwrap();
    }
    store
        .save_team_job(&of_team("ttrun", "working", 0, false))
        .unwrap();
    for n in 0..3 {
        store
            .save_team_job(&of_team(&format!("tl00{n}"), "done", n, true))
            .unwrap();
    }
    store
        .save_team_job(&crate::team::tests::job("to000", work, lucky, "done", 0))
        .unwrap();
    // Work's own (old) tasks: the legacy ones and the one from before teams.
    let mut removed = store.prune_team_jobs(work, 1).unwrap();
    removed.sort();
    assert_eq!(removed, ["tl000", "tl001", "to000"], "never its team tasks");
    // The team's: the newest two finished stay, running and old ones untouched.
    let mut removed = store.prune_team_tasks("gaaaaa", 2).unwrap();
    removed.sort();
    assert_eq!(removed, ["tt000", "tt001"]);
    let mut left: Vec<String> = store
        .list_team_jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    left.sort();
    assert_eq!(left, ["tl002", "tt002", "tt003", "ttrun"]);
}

/// A goal's accepted tasks stay while its integration branch still needs them: one not merged
/// yet always, the others until the person lands the branch (or archives the goal).
#[test]
fn pruning_keeps_what_a_goals_integration_branch_still_needs() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let lucky = account(&mut store, "Lucky");
    store
        .create_team(&team(
            "gaaaaa",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    let at = |second: i64| Timestamp::from_second(second).unwrap();
    store
        .save_team_goal(&TeamGoalRecord {
            id: "oaaaaa".to_owned(),
            team: "gaaaaa".to_owned(),
            title: "Ship it".to_owned(),
            folder: "/repo".to_owned(),
            session: None,
            lead: Some(work),
            state: "idle".to_owned(),
            is_archived: false,
            lead_changes: "[]".to_owned(),
            created_at: at(1),
            updated_at: at(1),
        })
        .unwrap();
    let task = |id: &str, second: i64, goal: Option<&str>| crate::TeamJobRecord {
        team: Some("gaaaaa".to_owned()),
        role: Some("coding".to_owned()),
        goal: goal.map(str::to_owned),
        folder: "/repo".to_owned(),
        ..crate::team::tests::job(id, work, lucky, "done", second)
    };
    // Oldest first: two of the goal (one merged, one waiting), then two of no goal.
    for (id, second, goal) in [
        ("tg000", 1, Some("oaaaaa")),
        ("tg001", 2, Some("oaaaaa")),
        ("tn000", 3, None),
        ("tn001", 4, None),
    ] {
        store.save_team_job(&task(id, second, goal)).unwrap();
    }
    let mut integration = crate::TeamIntegrationRecord {
        team: "gaaaaa".to_owned(),
        goal: "oaaaaa".to_owned(),
        repository: "/repo".to_owned(),
        branch: "cm/goal/oaaaaa".to_owned(),
        base: "b".repeat(40),
        head: Some("b".repeat(40)),
        work_branch: Some("main".to_owned()),
        synced: None,
        worktree: None,
        state: "idle".to_owned(),
        problem: None,
        note: None,
        last_check: None,
        final_rounds: 0,
        landed: None,
        created_at: at(1),
        updated_at: at(1),
    };
    store.save_team_integration(&integration).unwrap();
    for (job, state) in [("tg000", "merged"), ("tg001", "queued")] {
        store
            .save_team_merge_item(&crate::TeamMergeItemRecord {
                job: job.to_owned(),
                goal: "oaaaaa".to_owned(),
                repository: "/repo".to_owned(),
                state: state.to_owned(),
                commit: "c".repeat(40),
                queued_at: at(1),
                at: at(1),
                conflict_files: Vec::new(),
                integration_job: None,
                rounds: 0,
                merge_commit: None,
                note: None,
            })
            .unwrap();
    }
    assert_eq!(
        store.prune_team_tasks("gaaaaa", 0).unwrap(),
        ["tn001", "tn000"],
        "the goal's tasks stay while its branch has not landed"
    );
    integration.state = "landed".to_owned();
    store.save_team_integration(&integration).unwrap();
    assert_eq!(
        store.prune_team_tasks("gaaaaa", 0).unwrap(),
        ["tg000"],
        "landed: only the one still waiting to be merged stays"
    );
    assert_eq!(
        store.team_merge_item("tg001").unwrap().unwrap().state,
        "queued"
    );
}

#[test]
fn task_numbers_never_repeat() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    assert_eq!(store.take_team_task_numbers("gaaaaa", 3).unwrap(), 1);
    assert_eq!(store.take_team_task_numbers("gaaaaa", 1).unwrap(), 4);
    assert!(store.take_team_task_numbers("gnopee", 1).is_err());
}

#[test]
fn activity_is_numbered_paged_and_keeps_the_newest() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    let batch: Vec<(Timestamp, String)> = (0..MAX_TEAM_ACTIVITY + 5)
        .map(|n| (at(i64::try_from(n).unwrap()), format!("{{\"n\":{n}}}")))
        .collect();
    let added = store.append_team_activity("gaaaaa", &batch[..3]).unwrap();
    assert_eq!(
        added.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    store.append_team_activity("gaaaaa", &batch[3..]).unwrap();
    let (page, has_earlier) = store.team_activity("gaaaaa", None, 2).unwrap();
    assert_eq!(
        page.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [2004, 2005]
    );
    assert!(has_earlier);
    let (older, _) = store.team_activity("gaaaaa", Some(2004), 1).unwrap();
    assert_eq!(
        older,
        [TeamActivityRecord {
            team: "gaaaaa".to_owned(),
            seq: 2003,
            at: at(2002),
            body: "{\"n\":2002}".to_owned(),
        }]
    );
    let (all, has_earlier) = store.team_activity("gaaaaa", None, 5000).unwrap();
    assert_eq!(all.len(), MAX_TEAM_ACTIVITY);
    assert_eq!(all[0].seq, 6, "the oldest went");
    assert!(!has_earlier);
}

#[test]
fn holds_are_kept_once_and_go_with_their_account() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    let held = TeamWorkerRecord::Account(work);
    let agent = TeamWorkerRecord::Agent("a7k2".to_owned());
    assert!(store.set_team_worker_hold(&held, true, at(2)).unwrap());
    assert!(!store.set_team_worker_hold(&held, true, at(3)).unwrap());
    assert!(store.set_team_worker_hold(&agent, true, at(1)).unwrap());
    assert_eq!(
        store.team_worker_holds().unwrap(),
        [agent.clone(), held.clone()]
    );
    assert!(store.set_team_worker_hold(&agent, false, at(4)).unwrap());
    store.delete_instance(work, false).unwrap();
    assert!(store.team_worker_holds().unwrap().is_empty());
    assert_eq!(TeamWorkerRecord::from_key(&held.key()), Some(held));
    assert_eq!(TeamWorkerRecord::from_key("agent:"), None);
    assert_eq!(TeamWorkerRecord::from_key("account:nope"), None);
}

#[test]
fn checks_and_review_policy_belong_to_the_team() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    assert_eq!(
        store.teams_review_policy("gaaaaa").unwrap(),
        TeamReviewPolicyRecord::default()
    );
    let policy = TeamReviewPolicyRecord {
        check_rounds: 10,
        digest_minutes: 1440,
        digest_tasks: 100,
    };
    store.set_teams_review_policy("gaaaaa", &policy).unwrap();
    assert_eq!(store.teams_review_policy("gaaaaa").unwrap(), policy);
    assert!(
        store
            .set_teams_review_policy(
                "gaaaaa",
                &TeamReviewPolicyRecord {
                    check_rounds: 11,
                    ..policy
                }
            )
            .is_err()
    );
    assert!(store.teams_review_policy("gnopee").is_err());
    let check = TeamCheckRecord {
        team: "gaaaaa".to_owned(),
        folder: "/Users/a/repo".to_owned(),
        check_command: Some("just test".to_owned()),
        check_timeout_minutes: 15,
    };
    store.set_teams_check(&check).unwrap();
    assert_eq!(
        store.teams_check("gaaaaa", "/Users/a/repo").unwrap(),
        Some(check.clone())
    );
    assert_eq!(
        store.teams_checks("gaaaaa").unwrap(),
        std::slice::from_ref(&check)
    );
    assert!(
        store
            .set_teams_check(&TeamCheckRecord {
                check_timeout_minutes: 121,
                ..check.clone()
            })
            .is_err()
    );
    assert!(
        store
            .set_teams_check(&TeamCheckRecord {
                team: "gnopee".to_owned(),
                ..check
            })
            .is_err()
    );
}

#[test]
fn goals_are_listed_newest_first() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    let goal = |id: &str, created: i64| TeamGoalRecord {
        id: id.to_owned(),
        team: "gaaaaa".to_owned(),
        title: "Ship it".to_owned(),
        folder: "/Users/a/repo".to_owned(),
        session: Some("0f9c1d6e-7b7a-4c55-9a43-3b2d7c1e8a10".to_owned()),
        lead: Some(work),
        state: "running".to_owned(),
        is_archived: false,
        lead_changes: "[]".to_owned(),
        created_at: at(created),
        updated_at: at(created),
    };
    store.save_team_goal(&goal("oaaaaa", 1)).unwrap();
    store.save_team_goal(&goal("obbbbb", 2)).unwrap();
    let mut changed = goal("oaaaaa", 1);
    changed.state = "idle".to_owned();
    changed.is_archived = true;
    store.save_team_goal(&changed).unwrap();
    let ids: Vec<String> = store
        .team_goals("gaaaaa")
        .unwrap()
        .into_iter()
        .map(|goal| goal.id)
        .collect();
    assert_eq!(ids, ["obbbbb", "oaaaaa"]);
    assert_eq!(store.team_goal("oaaaaa").unwrap(), Some(changed));
    assert_eq!(store.all_team_goals().unwrap().len(), 2);
    assert!(
        store
            .save_team_goal(&TeamGoalRecord {
                state: "lost".to_owned(),
                ..goal("occccc", 3)
            })
            .is_err()
    );
    store.delete_instance(work, false).unwrap();
    assert_eq!(store.team_goal("obbbbb").unwrap().unwrap().lead, None);
}
