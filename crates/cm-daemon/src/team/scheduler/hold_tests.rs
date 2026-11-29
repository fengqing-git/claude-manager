//! Agents held back while this Mac is close to its limit of open files (`open_files`).

use cm_proto::{
    HostAgentKind, TeamEligibility, TeamJobState, TeamPriority, TeamRestReason, TeamWorkerKind,
};
use jiff::Timestamp;

use super::super::super::board::tests::entry;
use super::super::rest::Rest;
use super::tests::{Bench, bench, queued, reason, started};
use super::*;

const CODEX: &str = "a0001";

/// Lucky and Other take one task each; Codex on this Mac takes two.
fn with_codex() -> Bench {
    let mut bench = bench();
    let leader = bench.leader;
    bench.world.leaders.get_mut(&leader).unwrap().agents = vec![AgentSlot {
        id: CODEX.into(),
        name: "Codex".into(),
        kind: HostAgentKind::Codex,
        model: None,
        effort: None,
        concurrency: 2,
        is_available: true,
    }];
    bench
}

fn only_codex(bench: &mut Bench, id: &str) {
    bench.board.get_mut(id).unwrap().job.eligibility = TeamEligibility {
        kinds: vec![TeamWorkerKind::Codex],
        ..TeamEligibility::default()
    };
}

#[test]
fn held_agents_start_nothing_while_accounts_go_on() {
    let mut bench = with_codex();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    bench.world.agents_held = true;
    queued(&mut bench.board, "t0cdx", leader, TeamPriority::Urgent, 1);
    only_codex(&mut bench, "t0cdx");
    queued(&mut bench.board, "t0any", leader, TeamPriority::Normal, 2);
    queued(&mut bench.board, "t0two", leader, TeamPriority::Normal, 3);
    queued(&mut bench.board, "t0thr", leader, TeamPriority::Normal, 4);
    let plan_one = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_one),
        [
            ("t0any", &WorkerKey::Account(lucky)),
            ("t0two", &WorkerKey::Account(other)),
        ],
        "accounts take what they can; nothing goes to Codex"
    );
    assert!(
        plan_one.yields.is_empty(),
        "nothing pauses for the urgent one"
    );
    assert_eq!(
        reason(&bench.board, "t0cdx"),
        Some(TeamWaitReason::OpenFilesLimit)
    );
    assert_eq!(
        reason(&bench.board, "t0thr"),
        Some(TeamWaitReason::WorkersBusy),
        "the accounts are full; Codex could take it but is held"
    );

    bench.world.agents_held = false;
    let plan_two = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_two),
        [
            ("t0cdx", &WorkerKey::Agent(CODEX.into())),
            ("t0thr", &WorkerKey::Agent(CODEX.into())),
        ],
        "let go, Codex takes the waiting tasks"
    );
    assert_eq!(reason(&bench.board, "t0cdx"), None);
}

#[test]
fn a_task_going_on_with_its_agent_waits_while_agents_are_held() {
    let mut bench = with_codex();
    let (leader, lucky) = (bench.leader, bench.lucky);
    let mut back = entry("t0bak", leader, lucky, TeamJobState::ChangesRequested);
    back.job.helper = None;
    back.job.agent = Some(CODEX.into());
    back.job.helper_name = "Codex".into();
    bench.board.insert(back);
    bench.world.agents_held = true;
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    assert_eq!(
        reason(&bench.board, "t0bak"),
        Some(TeamWaitReason::OpenFilesLimit),
        "it stays with Codex rather than move to an account"
    );

    bench.world.agents_held = false;
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0bak", &WorkerKey::Agent(CODEX.into()))]);
    assert!(!plan.starts[0].is_fresh, "it goes on in its conversation");
}

#[test]
fn the_hold_is_named_before_a_resting_account() {
    let mut bench = with_codex();
    let leader = bench.leader;
    for account in [bench.lucky, bench.other] {
        bench.world.resting.insert(
            WorkerKey::Account(account),
            Rest {
                until: Timestamp::from_second(1_000).unwrap(),
                reason: TeamRestReason::StartFailures,
                window: None,
            },
        );
    }
    bench.world.agents_held = true;
    queued(&mut bench.board, "t0any", leader, TeamPriority::Normal, 1);
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    assert_eq!(
        reason(&bench.board, "t0any"),
        Some(TeamWaitReason::OpenFilesLimit)
    );

    bench.world.agents_held = false;
    assert_eq!(
        started(&plan(&mut bench.board, &bench.world)),
        [("t0any", &WorkerKey::Agent(CODEX.into()))]
    );
}

#[test]
fn a_task_no_agent_could_take_says_nothing_of_the_hold() {
    let mut bench = with_codex();
    let (leader, other) = (bench.leader, bench.other);
    bench.world.agents_held = true;
    queued(&mut bench.board, "t0gem", leader, TeamPriority::Normal, 1);
    bench.board.get_mut("t0gem").unwrap().job.eligibility = TeamEligibility {
        kinds: vec![TeamWorkerKind::Gemini],
        ..TeamEligibility::default()
    };
    queued(&mut bench.board, "t0oth", leader, TeamPriority::Normal, 2);
    bench.board.get_mut("t0oth").unwrap().job.eligibility = TeamEligibility {
        accounts: vec![other],
        ..TeamEligibility::default()
    };
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0oth", &WorkerKey::Account(other))]);
    assert_eq!(
        reason(&bench.board, "t0gem"),
        Some(TeamWaitReason::NoEligibleWorker)
    );
}
