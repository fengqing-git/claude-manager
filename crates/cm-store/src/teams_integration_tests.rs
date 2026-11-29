use pretty_assertions::assert_eq;

use super::*;
use crate::TeamGoalRecord;
use crate::teams::tests::{at, role, team};

const REPO: &str = "/Users/a/repo";

fn goal(id: &str, team: &str) -> TeamGoalRecord {
    TeamGoalRecord {
        id: id.to_owned(),
        team: team.to_owned(),
        title: "Ship the editor".to_owned(),
        folder: REPO.to_owned(),
        session: None,
        lead: None,
        state: "idle".to_owned(),
        is_archived: false,
        lead_changes: "[]".to_owned(),
        created_at: at(1),
        updated_at: at(1),
    }
}

fn store_with_goal() -> Store {
    let mut store = Store::open_in_memory().unwrap();
    store
        .create_team(&team("gaaaaa", vec![role("lead", vec![])]))
        .unwrap();
    store
        .create_team(&team("gbbbbb", vec![role("lead", vec![])]))
        .unwrap();
    store.save_team_goal(&goal("oaaaaa", "gaaaaa")).unwrap();
    store
}

fn integration(goal: &str) -> TeamIntegrationRecord {
    TeamIntegrationRecord {
        team: "gaaaaa".to_owned(),
        goal: goal.to_owned(),
        repository: REPO.to_owned(),
        branch: format!("cm/goal/{goal}"),
        base: "b".repeat(40),
        head: None,
        work_branch: Some("main".to_owned()),
        synced: Some("b".repeat(40)),
        worktree: None,
        state: "idle".to_owned(),
        problem: None,
        note: None,
        last_check: None,
        final_rounds: 0,
        landed: None,
        created_at: at(10),
        updated_at: at(10),
    }
}

fn item(job: &str, queued: i64) -> TeamMergeItemRecord {
    TeamMergeItemRecord {
        job: job.to_owned(),
        goal: "oaaaaa".to_owned(),
        repository: REPO.to_owned(),
        state: "queued".to_owned(),
        commit: "c".repeat(40),
        queued_at: at(queued),
        at: at(queued),
        conflict_files: Vec::new(),
        integration_job: None,
        rounds: 0,
        merge_commit: None,
        note: None,
    }
}

fn insert_job(store: &Store, id: &str) {
    store
        .conn
        .execute(
            "INSERT INTO team_jobs (id, leader_id, title, state, timeout_minutes, created_at, \
             updated_at, number, rank, team_id, role_id, goal_id) \
             VALUES (?1, '0192f7a0-0001-7000-8000-000000000001', 'T', 'done', 240, 0, 0, 1, 0, \
             'gaaaaa', 'coding', 'oaaaaa')",
            [id],
        )
        .unwrap();
}

fn def(id: &str, command: &str) -> TeamCheckDefRecord {
    TeamCheckDefRecord {
        id: id.to_owned(),
        name: None,
        command: command.to_owned(),
        timeout_minutes: 10,
        platform: None,
        on_task: true,
        on_merge: false,
        on_final: false,
    }
}

#[test]
fn an_integration_keeps_what_it_says_and_its_creation_time() {
    let mut store = store_with_goal();
    assert!(store.team_integrations("gaaaaa").unwrap().is_empty());
    let first = integration("oaaaaa");
    store.save_team_integration(&first).unwrap();
    let changed = TeamIntegrationRecord {
        head: Some("d".repeat(40)),
        state: "passed".to_owned(),
        problem: Some("sync_conflict".to_owned()),
        note: Some("src/a.rs".to_owned()),
        last_check: Some("{\"when\":\"final\"}".to_owned()),
        final_rounds: 1,
        landed: Some("{}".to_owned()),
        worktree: Some(format!("{REPO}/.claude/worktrees/cm-goal-oaaaaa")),
        created_at: at(99),
        updated_at: at(20),
        ..first.clone()
    };
    store.save_team_integration(&changed).unwrap();
    let read = store.team_integration("oaaaaa", REPO).unwrap().unwrap();
    assert_eq!(
        read,
        TeamIntegrationRecord {
            created_at: at(10),
            ..changed.clone()
        }
    );
    assert_eq!(
        store.team_integrations("gaaaaa").unwrap(),
        std::slice::from_ref(&read)
    );
    assert_eq!(store.all_team_integrations().unwrap(), [read]);
    assert!(store.team_integrations("gbbbbb").unwrap().is_empty());
    assert!(store.team_integrations("gnopee").is_err());
}

#[test]
fn an_integration_belongs_to_its_goals_team_and_branch() {
    let mut store = store_with_goal();
    let not_its_team = TeamIntegrationRecord {
        team: "gbbbbb".to_owned(),
        ..integration("oaaaaa")
    };
    assert!(store.save_team_integration(&not_its_team).is_err());
    assert!(
        store.save_team_integration(&integration("ozzzzz")).is_err(),
        "no such goal"
    );
    for wrong in [
        TeamIntegrationRecord {
            branch: "main".to_owned(),
            ..integration("oaaaaa")
        },
        TeamIntegrationRecord {
            state: "lost".to_owned(),
            ..integration("oaaaaa")
        },
        TeamIntegrationRecord {
            base: "abc".to_owned(),
            ..integration("oaaaaa")
        },
        TeamIntegrationRecord {
            final_rounds: 4,
            ..integration("oaaaaa")
        },
    ] {
        assert!(store.save_team_integration(&wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn the_queue_keeps_acceptance_order_and_goes_with_its_tasks() {
    let mut store = store_with_goal();
    assert!(
        store.save_team_merge_item(&item("t0001", 5)).is_err(),
        "the integration must exist first"
    );
    store.save_team_integration(&integration("oaaaaa")).unwrap();
    for (job, queued) in [("t0002", 7), ("t0001", 5), ("t0003", 7)] {
        insert_job(&store, job);
        store.save_team_merge_item(&item(job, queued)).unwrap();
    }
    let order: Vec<String> = store
        .team_merge_items("oaaaaa", REPO)
        .unwrap()
        .into_iter()
        .map(|item| item.job)
        .collect();
    assert_eq!(order, ["t0001", "t0002", "t0003"]);

    let stopped = TeamMergeItemRecord {
        state: "conflict".to_owned(),
        conflict_files: vec!["src/a.rs".to_owned(), "src/b.rs".to_owned()],
        integration_job: Some("t0004".to_owned()),
        rounds: 1,
        at: at(9),
        ..item("t0001", 5)
    };
    store.save_team_merge_item(&stopped).unwrap();
    assert_eq!(store.team_merge_item("t0001").unwrap(), Some(stopped));

    // Its integration task goes: the item waits for another.
    insert_job(&store, "t0004");
    store.delete_team_job("t0004").unwrap();
    assert_eq!(
        store
            .team_merge_item("t0001")
            .unwrap()
            .unwrap()
            .integration_job,
        None
    );
    store.delete_team_job("t0002").unwrap();
    assert!(store.team_merge_item("t0002").unwrap().is_none());
    // A row whose task went some other way is dropped when all are read.
    store
        .conn
        .execute("DELETE FROM team_jobs WHERE id = 't0003'", [])
        .unwrap();
    let left: Vec<String> = store
        .all_team_merge_items()
        .unwrap()
        .into_iter()
        .map(|item| item.job)
        .collect();
    assert_eq!(left, ["t0001"]);
    assert!(store.delete_team_merge_item("t0001").unwrap());
    assert!(!store.delete_team_merge_item("t0001").unwrap());
    assert!(
        store
            .save_team_merge_item(&TeamMergeItemRecord {
                state: "skipped".to_owned(),
                ..item("t0001", 5)
            })
            .is_err()
    );
}

#[test]
fn deleting_the_team_takes_its_integrations_queue_and_checks() {
    let mut store = store_with_goal();
    store.save_team_integration(&integration("oaaaaa")).unwrap();
    insert_job(&store, "t0001");
    store.save_team_merge_item(&item("t0001", 5)).unwrap();
    store
        .set_team_check_defs("gaaaaa", REPO, &[def("e2e", "just e2e")])
        .unwrap();
    store.delete_team("gaaaaa").unwrap();
    assert!(store.team_integration("oaaaaa", REPO).unwrap().is_none());
    assert!(store.team_merge_item("t0001").unwrap().is_none());
    assert!(store.team_check_defs("gaaaaa", REPO).unwrap().is_empty());
}

#[test]
fn a_check_list_keeps_its_order_and_the_old_command_follows_default() {
    let mut store = store_with_goal();
    let mut e2e = def("e2e", "just e2e");
    e2e.name = Some("End to end".to_owned());
    e2e.platform = Some("mac".to_owned());
    e2e.on_task = false;
    e2e.on_final = true;
    e2e.timeout_minutes = 60;
    let list = [e2e.clone(), def("default", "just test")];
    store.set_team_check_defs("gaaaaa", REPO, &list).unwrap();
    assert_eq!(store.team_check_defs("gaaaaa", REPO).unwrap(), list);
    let check = store.teams_check("gaaaaa", REPO).unwrap().unwrap();
    assert_eq!(check.check_command.as_deref(), Some("just test"));
    assert_eq!(
        store.team_check_def_lists("gaaaaa").unwrap(),
        std::collections::BTreeMap::from([(REPO.to_owned(), list.to_vec())])
    );

    // An older app changes the command: `default` follows, in its place, with its settings.
    store
        .set_teams_check(&crate::TeamCheckRecord {
            team: "gaaaaa".to_owned(),
            folder: REPO.to_owned(),
            check_command: Some("  cargo test  ".to_owned()),
            check_timeout_minutes: 20,
        })
        .unwrap();
    let read = store.team_check_defs("gaaaaa", REPO).unwrap();
    assert_eq!(read[0], e2e);
    assert_eq!(read[1].command, "cargo test");
    assert_eq!(read[1].timeout_minutes, 20);

    // …and removing it removes `default` only.
    store
        .set_teams_check(&crate::TeamCheckRecord {
            team: "gaaaaa".to_owned(),
            folder: REPO.to_owned(),
            check_command: None,
            check_timeout_minutes: 20,
        })
        .unwrap();
    assert_eq!(
        store.team_check_defs("gaaaaa", REPO).unwrap(),
        [e2e.clone()]
    );

    // A list without `default` leaves the old command empty; an empty list removes all.
    store
        .set_team_check_defs("gaaaaa", REPO, std::slice::from_ref(&e2e))
        .unwrap();
    assert_eq!(
        store
            .teams_check("gaaaaa", REPO)
            .unwrap()
            .unwrap()
            .check_command,
        None
    );
    store.set_team_check_defs("gaaaaa", REPO, &[]).unwrap();
    assert!(store.team_check_defs("gaaaaa", REPO).unwrap().is_empty());
}

#[test]
fn the_schema_refuses_checks_it_cannot_run() {
    let mut store = store_with_goal();
    for wrong in [
        def("Bad Id", "x"),
        def("", "x"),
        def(&"a".repeat(33), "x"),
        def("x", ""),
        def("x", &"y".repeat(4097)),
        TeamCheckDefRecord {
            on_task: false,
            ..def("x", "y")
        },
        TeamCheckDefRecord {
            platform: Some("bsd".to_owned()),
            ..def("x", "y")
        },
        TeamCheckDefRecord {
            timeout_minutes: 0,
            ..def("x", "y")
        },
    ] {
        assert!(
            store
                .set_team_check_defs("gaaaaa", REPO, std::slice::from_ref(&wrong))
                .is_err(),
            "{wrong:?}"
        );
    }
    assert!(
        store
            .set_team_check_defs("gaaaaa", REPO, &[def("x", "a"), def("x", "b")])
            .is_err(),
        "ids are unique in a project"
    );
    assert!(
        store
            .set_team_check_defs("gnopee", REPO, &[def("x", "a")])
            .is_err()
    );
}

#[test]
fn a_tasks_links_are_kept_apart_and_go_with_it() {
    let mut store = store_with_goal();
    insert_job(&store, "t0001");
    let links = TeamJobLinksRecord {
        job: "t0001".to_owned(),
        review: Some("{\"round\":1}".to_owned()),
        reviews: None,
        escalation: Some("{\"level\":2}".to_owned()),
        integrates: None,
        updated_at: at(3),
    };
    store.save_team_job_links(&links).unwrap();
    assert_eq!(store.team_job_links("t0001").unwrap(), Some(links.clone()));
    // Phase 1's dispatch row of the same task is another row: writing it leaves the links.
    store
        .save_team_job_dispatch(&crate::TeamJobDispatchRecord {
            job: "t0001".to_owned(),
            work: Some("{}".to_owned()),
            placement: None,
            updated_at: at(4),
        })
        .unwrap();
    assert_eq!(
        store.all_team_job_links().unwrap(),
        std::slice::from_ref(&links)
    );
    store
        .save_team_job_links(&TeamJobLinksRecord {
            review: None,
            escalation: None,
            ..links
        })
        .unwrap();
    assert!(store.team_job_links("t0001").unwrap().is_none());

    insert_job(&store, "t0002");
    store
        .save_team_job_links(&TeamJobLinksRecord {
            job: "t0002".to_owned(),
            review: None,
            reviews: Some("{}".to_owned()),
            escalation: None,
            integrates: Some("{}".to_owned()),
            updated_at: at(5),
        })
        .unwrap();
    store.delete_team_job("t0002").unwrap();
    assert!(store.team_job_links("t0002").unwrap().is_none());
}

#[test]
fn a_reset_clears_phase_two() {
    let mut store = store_with_goal();
    store.save_team_integration(&integration("oaaaaa")).unwrap();
    insert_job(&store, "t0001");
    store.save_team_merge_item(&item("t0001", 5)).unwrap();
    store
        .set_team_check_defs("gaaaaa", REPO, &[def("default", "make")])
        .unwrap();
    store
        .save_team_job_links(&TeamJobLinksRecord {
            job: "t0001".to_owned(),
            review: None,
            reviews: None,
            escalation: Some("{}".to_owned()),
            integrates: None,
            updated_at: at(1),
        })
        .unwrap();
    store.erase(&[], &[]).unwrap();
    for table in [
        "team_integrations",
        "team_merge_queue",
        "team_check_defs",
        "team_job_links",
    ] {
        let rows: i64 = store
            .conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(rows, 0, "{table}");
    }
}
