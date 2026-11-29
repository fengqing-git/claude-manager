use cm_model::InstanceId;
use cm_proto::{TeamEligibility, TeamJobState, TeamNewTask, TeamWorkerKind};

use super::super::super::board::tests::entry;
use super::*;
use crate::team::roles::place::QueueKey;

fn new_task(title: &str) -> TeamNewTask {
    TeamNewTask {
        title: title.into(),
        task: format!("Do {title}"),
        criteria: None,
        priority: None,
        risk: None,
        eligibility: None,
        depends_on: Vec::new(),
        base: None,
        model: None,
        effort: None,
        timeout_minutes: None,
        work: None,
        role: None,
    }
}

#[test]
fn new_tasks_name_who_may_do_them_and_what_they_wait_for() {
    let (leader, helper, stranger) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let mut board = Board::default();
    let mut existing = entry("t0old", leader, helper, TeamJobState::Review);
    existing.job.number = 12;
    board.insert(existing);
    let agents = vec!["a0001".to_owned()];

    let mut task = new_task("one");
    task.depends_on = vec!["T-0012".into(), "#1".into()];
    task.eligibility = Some(TeamEligibility {
        accounts: vec![helper],
        agents: agents.clone(),
        kinds: vec![TeamWorkerKind::Codex],
    });
    let checked = check(
        task,
        1,
        &board,
        &QueueKey::Leader(leader),
        &[helper],
        &agents,
    )
    .unwrap();
    assert!(matches!(
        checked.depends_on.as_slice(),
        [Dependency::Existing(id), Dependency::Earlier(1)] if id == "t0old"
    ));
    assert_eq!(checked.base, "HEAD");
    // Tasks have no time limit: any number is taken and ignored.
    for minutes in [0, 180, u32::MAX] {
        let mut task = new_task("timed");
        task.timeout_minutes = Some(minutes);
        assert!(
            check(
                task,
                0,
                &board,
                &QueueKey::Leader(leader),
                &[helper],
                &agents
            )
            .is_ok()
        );
    }

    for (bad, why) in [
        (vec!["#1"], "a task cannot wait for itself or a later one"),
        (vec!["T-0099"], "unknown"),
        (vec!["nonsense!"], "not a reference"),
    ] {
        let mut task = new_task("bad");
        task.depends_on = bad.into_iter().map(str::to_owned).collect();
        assert!(
            check(
                task,
                0,
                &board,
                &QueueKey::Leader(leader),
                &[helper],
                &agents
            )
            .is_err(),
            "{why}"
        );
    }
    let mut task = new_task("someone else's");
    task.eligibility = Some(TeamEligibility {
        accounts: vec![stranger],
        ..TeamEligibility::default()
    });
    assert!(
        check(
            task,
            0,
            &board,
            &QueueKey::Leader(leader),
            &[helper],
            &agents
        )
        .is_err()
    );
    let mut task = new_task("other main account");
    task.depends_on = vec!["T-0012".into()];
    assert!(
        check(
            task,
            0,
            &board,
            &QueueKey::Leader(InstanceId::generate()),
            &[helper],
            &agents
        )
        .is_err(),
        "another main account's tasks do not exist for it"
    );
    let mut task = new_task("flag");
    task.base = Some("--upload-pack=x".into());
    assert!(
        check(
            task,
            0,
            &board,
            &QueueKey::Leader(leader),
            &[helper],
            &agents
        )
        .is_err()
    );
}

#[test]
fn dependencies_never_go_round_in_a_circle() {
    let (leader, helper) = (InstanceId::generate(), InstanceId::generate());
    let mut board = Board::default();
    for (id, number) in [("t000a", 1), ("t000b", 2), ("t000c", 3)] {
        let mut task = entry(id, leader, helper, TeamJobState::Queued);
        task.job.number = number;
        board.insert(task);
    }
    board.get_mut("t000b").unwrap().job.depends_on = vec!["t000a".into()];
    board.get_mut("t000c").unwrap().job.depends_on = vec!["t000b".into()];
    assert!(
        dependencies(
            &board,
            &QueueKey::Leader(leader),
            "t000a",
            &["T-0003".into()]
        )
        .is_err()
    );
    assert!(
        dependencies(
            &board,
            &QueueKey::Leader(leader),
            "t000a",
            &["t000a".into()]
        )
        .is_err()
    );
    assert_eq!(
        dependencies(
            &board,
            &QueueKey::Leader(leader),
            "t000c",
            &["1".into(), "t000a".into()]
        )
        .unwrap(),
        ["t000a"],
        "named twice, kept once"
    );
}

#[test]
fn criteria_may_be_cleared_but_not_overlong() {
    assert_eq!(criteria("  ").unwrap(), None);
    assert_eq!(
        criteria("Tests pass").unwrap().as_deref(),
        Some("Tests pass")
    );
    assert!(criteria(&"x".repeat(MAX_CRITERIA_BYTES + 1)).is_err());
}
