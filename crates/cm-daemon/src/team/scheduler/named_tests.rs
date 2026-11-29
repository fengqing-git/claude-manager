//! A task the main account hands to a resting worker by name (`delegate`).

use cm_proto::{HostAgentKind, TeamPriority, TeamRestReason, TeamWorkerKind};
use jiff::Timestamp;

use super::super::rest::Rest;
use super::tests::{Bench, bench, queued, reason, started};
use super::*;

const AGY: &str = "a0agy";

/// Lucky and Other, and Antigravity on this Mac resting for its usage limit for days.
fn with_resting_agent() -> Bench {
    let mut bench = bench();
    let leader = bench.leader;
    bench.world.leaders.get_mut(&leader).unwrap().agents = vec![AgentSlot {
        id: AGY.into(),
        name: "Antigravity".into(),
        kind: HostAgentKind::Antigravity,
        model: None,
        effort: None,
        concurrency: 1,
        is_available: true,
    }];
    bench.world.resting.insert(
        WorkerKey::Agent(AGY.into()),
        Rest {
            until: Timestamp::from_second(5 * 24 * 3600).unwrap(),
            reason: TeamRestReason::Quota,
            window: None,
        },
    );
    bench
}

#[test]
fn a_task_handed_by_name_to_an_agent_resting_for_its_limit_starts_there() {
    let mut bench = with_resting_agent();
    let leader = bench.leader;
    queued(&mut bench.board, "t0agy", leader, TeamPriority::Normal, 1);
    bench.board.get_mut("t0agy").unwrap().job.agent = Some(AGY.into());
    assert!(
        plan(&mut bench.board, &bench.world).starts.is_empty(),
        "waits while nobody names it now"
    );
    assert_eq!(
        reason(&bench.board, "t0agy"),
        Some(TeamWaitReason::WorkerResting)
    );
    bench.board.get_mut("t0agy").unwrap().is_handed_now = true;
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0agy", &WorkerKey::Agent(AGY.into()))]);
}

#[test]
fn a_task_that_does_not_name_the_resting_agent_goes_elsewhere_or_waits() {
    let mut bench = with_resting_agent();
    let (leader, lucky) = (bench.leader, bench.lucky);
    queued(&mut bench.board, "t0any", leader, TeamPriority::Normal, 1);
    queued(&mut bench.board, "t0kind", leader, TeamPriority::Normal, 2);
    for id in ["t0any", "t0kind"] {
        bench.board.get_mut(id).unwrap().is_handed_now = true;
    }
    bench.board.get_mut("t0kind").unwrap().job.eligibility = cm_proto::TeamEligibility {
        kinds: vec![TeamWorkerKind::Antigravity],
        ..cm_proto::TeamEligibility::default()
    };
    // Lucky first: Antigravity's rest stands for a task it was not named for.
    bench.world.leaders.get_mut(&leader).unwrap().helpers = vec![lucky];
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0any", &WorkerKey::Account(lucky))]);
    assert_eq!(
        reason(&bench.board, "t0kind"),
        Some(TeamWaitReason::WorkerResting)
    );
}
