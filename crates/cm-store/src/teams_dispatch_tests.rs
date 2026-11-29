use pretty_assertions::assert_eq;

use super::*;
use crate::teams::tests::{account, agent, at, role, team};
use crate::{TeamDispatchRecord, TeamRecord};

fn insert_job(store: &Store, id: &str, leader: InstanceId, team: &str) {
    store
        .conn
        .execute(
            "INSERT INTO team_jobs (id, leader_id, title, state, timeout_minutes, created_at, \
             updated_at, number, rank, team_id, role_id) \
             VALUES (?1, ?2, 'T', 'queued', 240, 0, 0, 1, 0, ?3, 'coding')",
            params![id, leader.to_string(), team],
        )
        .unwrap();
}

fn profile(
    worker: TeamWorkerRecord,
    strengths: Option<&[&str]>,
    cost: Option<&str>,
) -> TeamWorkerProfileRecord {
    TeamWorkerProfileRecord {
        worker,
        strengths: strengths.map(|kinds| kinds.iter().map(|kind| (*kind).to_owned()).collect()),
        cost: cost.map(str::to_owned),
        updated_at: at(10),
    }
}

#[test]
fn a_team_keeps_its_dispatch_policy_and_role_kinds() {
    let mut store = Store::open_in_memory().unwrap();
    let mut coding = role("coding", vec![]);
    coding.kinds = Some(vec!["algorithm".to_owned(), "backend".to_owned()]);
    let mut record = team("gaaaaa", vec![role("lead", vec![]), coding]);
    record.dispatch = TeamDispatchRecord {
        cost: "saving".to_owned(),
        allow_borrowing: false,
        cross_review: "all".to_owned(),
        lead_does_small: false,
        lead_max_minutes: 5,
        max_running: Some(8),
        daily_run_hours: Some(12),
        goal_max_tasks: Some(40),
    };
    store.create_team(&record).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(read.dispatch, record.dispatch);
    assert_eq!(read.roles[0].kinds, None);
    assert_eq!(read.roles[1].kinds, record.roles[1].kinds);
    let mut changed = read;
    changed.dispatch = TeamDispatchRecord::default();
    changed.roles[1].kinds = Some(Vec::new());
    store.save_team(&changed).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(read.dispatch, TeamDispatchRecord::default());
    assert_eq!(
        read.roles[1].kinds,
        Some(Vec::new()),
        "none is not the preset's"
    );
    let bad = TeamRecord {
        dispatch: TeamDispatchRecord {
            cost: "free".to_owned(),
            ..TeamDispatchRecord::default()
        },
        ..read
    };
    assert!(
        store.save_team(&bad).is_err(),
        "the schema bounds the words"
    );
}

#[test]
fn profiles_are_kept_per_worker_and_go_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    agent(&mut store, "a7k2", "Codex");
    let worker = TeamWorkerRecord::Account(work);
    store
        .set_team_worker_profile(&profile(worker.clone(), Some(&["ui_design"]), None))
        .unwrap();
    store
        .set_team_worker_profile(&profile(
            TeamWorkerRecord::Agent("a7k2".to_owned()),
            None,
            Some("low"),
        ))
        .unwrap();
    store
        .set_team_worker_profile(&profile(
            worker.clone(),
            Some(&["docs", "testing"]),
            Some("high"),
        ))
        .unwrap();
    let listed = store.team_worker_profiles().unwrap();
    assert_eq!(
        listed,
        [
            profile(worker.clone(), Some(&["docs", "testing"]), Some("high")),
            profile(
                TeamWorkerRecord::Agent("a7k2".to_owned()),
                None,
                Some("low")
            ),
        ]
    );
    store
        .set_team_worker_profile(&profile(worker.clone(), None, None))
        .unwrap();
    assert_eq!(
        store.team_worker_profiles().unwrap().len(),
        1,
        "both left out removes it"
    );
    let unknown = profile(
        TeamWorkerRecord::Agent("nope".to_owned()),
        None,
        Some("low"),
    );
    assert!(store.set_team_worker_profile(&unknown).is_err());
    store.remove_host_agent("a7k2").unwrap();
    assert!(store.team_worker_profiles().unwrap().is_empty());
}

#[test]
fn agent_limits_keep_a_week_and_each_moment_once() {
    let mut store = Store::open_in_memory().unwrap();
    agent(&mut store, "a7k2", "Codex");
    let day = 24 * 3600 * 1000;
    let limit = |millis: i64, window: Option<&str>| AgentLimitRecord {
        agent: "a7k2".to_owned(),
        at: at(millis),
        resets_at: window.map(|_| at(millis + 3600 * 1000)),
        window: window.map(str::to_owned),
    };
    store
        .record_agent_limit(&limit(day, Some("weekly")))
        .unwrap();
    store.record_agent_limit(&limit(5 * day, None)).unwrap();
    store.record_agent_limit(&limit(5 * day, None)).unwrap();
    assert_eq!(store.agent_limits(at(0)).unwrap().len(), 2);
    store
        .record_agent_limit(&limit(9 * day, Some("five_hour")))
        .unwrap();
    assert_eq!(
        store.agent_limits(at(0)).unwrap(),
        [limit(5 * day, None), limit(9 * day, Some("five_hour"))],
        "older than 7 days goes"
    );
    assert_eq!(store.agent_limits(at(6 * day)).unwrap().len(), 1);
    for minute in 0..60 {
        store
            .record_agent_limit(&limit(9 * day + minute * 60_000 + 1, None))
            .unwrap();
    }
    assert_eq!(store.agent_limits(at(0)).unwrap().len(), MAX_AGENT_LIMITS);
    let unknown = AgentLimitRecord {
        agent: "nope".to_owned(),
        ..limit(day, None)
    };
    assert!(store.record_agent_limit(&unknown).is_err());
}

#[test]
fn a_task_keeps_its_work_and_placement_until_it_goes() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .create_team(&team(
            "gaaaaa",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    insert_job(&store, "t0001", work, "gaaaaa");
    insert_job(&store, "t0002", work, "gaaaaa");
    let row = |job: &str| TeamJobDispatchRecord {
        job: job.to_owned(),
        work: Some(r#"{"kind":"algorithm"}"#.to_owned()),
        placement: Some(r#"{"step":"role","at":"2027-01-15T08:00:00Z"}"#.to_owned()),
        updated_at: at(5),
    };
    store.save_team_job_dispatch(&row("t0001")).unwrap();
    store.save_team_job_dispatch(&row("t0002")).unwrap();
    store.save_team_job_dispatch(&row("t0003")).unwrap();
    assert_eq!(
        store.team_job_dispatch("t0001").unwrap(),
        Some(row("t0001"))
    );
    assert_eq!(
        store.team_job_dispatches().unwrap(),
        [row("t0001"), row("t0002")],
        "a row whose task is gone is dropped"
    );
    store
        .save_team_job_dispatch(&TeamJobDispatchRecord {
            work: None,
            placement: None,
            ..row("t0002")
        })
        .unwrap();
    assert_eq!(store.team_job_dispatch("t0002").unwrap(), None);
    store.delete_team("gaaaaa").unwrap();
    assert_eq!(store.team_job_dispatch("t0001").unwrap(), None);
}

#[test]
fn suggestions_are_decided_once_and_the_oldest_decided_go_first() {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    let suggestion = |id: &str, created: i64| TeamSuggestionRecord {
        id: id.to_owned(),
        team: "gaaaaa".to_owned(),
        goal: Some("oaaaaa".to_owned()),
        body: format!(r#"{{"id":"{id}"}}"#),
        state: "open".to_owned(),
        created_at: at(created),
        decided_at: None,
    };
    store
        .save_team_suggestion(&suggestion("saaaaa", 1))
        .unwrap();
    store
        .save_team_suggestion(&suggestion("sbbbbb", 2))
        .unwrap();
    let decided = store
        .decide_team_suggestion("saaaaa", "dismissed", at(50))
        .unwrap()
        .unwrap();
    assert_eq!(decided.state, "dismissed");
    assert_eq!(decided.decided_at, Some(at(50)));
    assert_eq!(
        store
            .decide_team_suggestion("saaaaa", "applied", at(60))
            .unwrap(),
        None,
        "only an open one is decided"
    );
    let more = TeamSuggestionRecord {
        body: r#"{"jobs":["t1","t2"]}"#.to_owned(),
        ..suggestion("sbbbbb", 2)
    };
    store.save_team_suggestion(&more).unwrap();
    assert_eq!(store.team_suggestion("sbbbbb").unwrap(), Some(more));
    assert_eq!(store.team_suggestions("gaaaaa", at(40)).unwrap().len(), 2);
    assert_eq!(
        store.team_suggestions("gaaaaa", at(51)).unwrap()[0].id,
        "sbbbbb",
        "decided before then is left out"
    );
    for n in 0..MAX_STORED_SUGGESTIONS {
        store
            .save_team_suggestion(&suggestion(&format!("s{n:05}"), 100 + n as i64))
            .unwrap();
    }
    assert!(
        store.team_suggestion("saaaaa").unwrap().is_none(),
        "decided goes first"
    );
    assert!(
        store.team_suggestion("sbbbbb").unwrap().is_none(),
        "then the oldest"
    );
    assert!(store.team_suggestions("gzzzzz", at(0)).is_err());
}

#[test]
fn risks_keep_their_level_and_only_high_wakes() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    for job in ["t0001", "t0002", "t0003"] {
        insert_job(&store, job, work, "gaaaaa");
    }
    store.set_team_job_risk("t0001", Some("low")).unwrap();
    store.set_team_job_risk("t0002", Some("medium")).unwrap();
    store.set_team_job_high_risk("t0003", true).unwrap();
    store.set_team_job_risk("t0009", Some("high")).unwrap();
    assert_eq!(store.team_high_risk_jobs().unwrap(), ["t0003"]);
    assert_eq!(
        store.team_job_risk_levels().unwrap(),
        [
            ("t0001".to_owned(), "low".to_owned()),
            ("t0002".to_owned(), "medium".to_owned()),
            ("t0003".to_owned(), "high".to_owned()),
        ]
    );
    store.set_team_job_risk("t0002", None).unwrap();
    assert!(store.set_team_job_risk("t0001", Some("huge")).is_err());
    assert_eq!(store.team_job_risk_levels().unwrap().len(), 2);
}

#[test]
fn states_are_read_for_the_tasks_named_only() {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .create_team(&team(
            "gaaaaa",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    insert_job(&store, "t0001", work, "gaaaaa");
    insert_job(&store, "t0002", work, "gaaaaa");
    let named = ["t0002".to_owned(), "t0009".to_owned()];
    assert_eq!(
        store.team_job_states(&named).unwrap(),
        [("t0002".to_owned(), "queued".to_owned())]
    );
    assert!(store.team_job_states(&[]).unwrap().is_empty());
    let many: Vec<String> = (0..1_200).map(|at| format!("t{at:04}")).collect();
    assert_eq!(store.team_job_states(&many).unwrap().len(), 2);
}

/// The team's daily run hours come from the runs its tasks recorded since a moment; the tasks
/// a goal counts against its budget leave out those Claude Manager made itself.
#[test]
fn a_teams_runs_since_midnight_and_a_goals_tasks_are_read_for_its_budgets() {
    let mut store = Store::open_in_memory().unwrap();
    let main = account(&mut store, "Main");
    store
        .create_team(&team(
            "gaaaaa",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    store
        .create_team(&team(
            "gbbbbb",
            vec![role("lead", vec![]), role("coding", vec![])],
        ))
        .unwrap();
    for (job, team) in [
        ("t0001", "gaaaaa"),
        ("t0002", "gaaaaa"),
        ("t0003", "gbbbbb"),
    ] {
        insert_job(&store, job, main, team);
        store
            .conn
            .execute(
                "UPDATE team_jobs SET goal_id = 'oaaaaa' WHERE id = ?1",
                [job],
            )
            .unwrap();
    }
    store
        .add_team_history(
            "t0001",
            "created",
            r#"{"kind":"created","by":"leader"}"#,
            at(1),
        )
        .unwrap();
    store
        .add_team_history(
            "t0002",
            "created",
            r#"{"kind":"created","by":"check"}"#,
            at(1),
        )
        .unwrap();
    store
        .add_team_history("t0001", "attempt", r#"{"kind":"attempt"}"#, at(5))
        .unwrap();
    store
        .add_team_history("t0002", "attempt", r#"{"kind":"attempt"}"#, at(20))
        .unwrap();
    store
        .add_team_history("t0003", "attempt", r#"{"kind":"attempt"}"#, at(20))
        .unwrap();
    let runs: Vec<_> = store
        .team_history_since("gaaaaa", "attempt", at(10))
        .unwrap()
        .into_iter()
        .map(|entry| entry.job)
        .collect();
    assert_eq!(runs, ["t0002"]);
    assert_eq!(
        store.team_goal_task_count("oaaaaa").unwrap(),
        2,
        "t0001 and t0003; t0002 is Claude Manager's own"
    );
    assert_eq!(store.team_goal_task_count("ozzzzz").unwrap(), 0);
}
