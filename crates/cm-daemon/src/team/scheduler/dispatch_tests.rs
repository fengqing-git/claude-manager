//! Picking the member for a task with a kind in a scheduling pass, without a daemon
//! (`docs/team-dispatch.md`〈挑人〉): the score, the hard conditions dispatch adds, the waits it
//! keeps in memory, pins, borrowed tasks and reasons.
#![cfg(unix)]

use std::time::Duration;

use cm_proto::{
    CostPreference, CostTier, TaskSize, TeamFallbackStep, TeamJobState, TeamMemberName,
    TeamMemberRef, TeamPlacement, TeamPlacementFactor, TeamPriority, TeamQuotaReading,
    TeamQuotaWindow, TeamWaitReason, TeamWork, WorkKind, WorkerEngine,
};
use cm_store::AgentLimitRecord;
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::super::board::tests::entry;
use super::super::super::dispatch::quota::of_agent;
use super::super::super::dispatch::route_tests::{CODEX, Lab, codex, gemini, lab, work};
use super::super::super::quota::Standing;
use super::super::plan::{Plan, WorkerKey, plan};

fn placement(step: TeamFallbackStep, role: &str, kind: Option<WorkKind>) -> TeamPlacement {
    TeamPlacement {
        step,
        role: Some(role.into()),
        from_role: None,
        kind,
        worker: None,
        factors: Vec::new(),
        is_pinned: false,
        suggestion: None,
        at: Timestamp::UNIX_EPOCH,
    }
}

fn kind_task(lab: &mut Lab, id: &str, role: &str, work: TeamWork) {
    let kind = work.kind;
    lab.queued(
        id,
        role,
        Some(work),
        Some(placement(TeamFallbackStep::Role, role, kind)),
    );
}

fn started(plan: &Plan) -> Vec<(&str, &WorkerKey)> {
    plan.starts
        .iter()
        .map(|planned| (planned.job.as_str(), &planned.worker))
        .collect()
}

fn pass(lab: &mut Lab) -> Plan {
    plan(&mut lab.board, &lab.world)
}

fn waiting(lab: &Lab, id: &str) -> cm_proto::TeamWaiting {
    lab.board
        .get(id)
        .and_then(|entry| entry.job.waiting.clone())
        .unwrap_or_else(|| panic!("{id} says why it waits"))
}

fn sized(kind: WorkKind, size: TaskSize) -> TeamWork {
    TeamWork {
        size: Some(size),
        ..work(kind)
    }
}

fn opus(lab: &Lab) -> WorkerKey {
    WorkerKey::Account(lab.opus)
}

fn sonnet(lab: &Lab) -> WorkerKey {
    WorkerKey::Account(lab.sonnet)
}

/// A running task of `role` on `worker`.
fn running(lab: &mut Lab, id: &str, role: &str, worker: &WorkerKey) {
    let mut busy = entry(id, lab.lead, lab.lead, TeamJobState::Working);
    match worker {
        WorkerKey::Account(account) => busy.job.helper = Some(*account),
        WorkerKey::Agent(agent) => {
            busy.job.helper = None;
            busy.job.agent = Some(agent.clone());
        }
    }
    busy.job.place = Some(cm_proto::TeamJobPlace {
        team: super::super::super::dispatch::route_tests::TEAM.into(),
        role: Some(role.into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: None,
        placement: None,
        flow: cm_proto::TeamJobFlow::default(),
    });
    lab.board.insert(busy);
}

#[test]
fn codex_takes_algorithm_in_coding_over_opus_and_says_why() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    kind_task(&mut lab, "t0alg", "coding", work(WorkKind::Algorithm));
    let plan = pass(&mut lab);
    assert_eq!(started(&plan), [("t0alg", &codex())]);
    assert_eq!(plan.placed, ["t0alg"]);
    let placed = lab.board.get("t0alg").unwrap().job.place.clone().unwrap();
    let placement = placed.placement.unwrap();
    assert_eq!(
        placement.worker,
        Some(TeamMemberName {
            worker: TeamMemberRef::Agent(CODEX.into()),
            name: "Codex".into(),
        })
    );
    assert_eq!(
        placement.factors,
        [
            TeamPlacementFactor::Strength {
                kind: WorkKind::Algorithm
            },
            TeamPlacementFactor::Headroom {
                percent: 80,
                is_estimate: true
            },
            TeamPlacementFactor::Cost {
                tier: CostTier::Medium,
                preference: CostPreference::Balanced
            },
        ]
    );
    // UI work in the same role goes to Opus.
    kind_task(&mut lab, "t0ui", "coding", work(WorkKind::Frontend));
    assert_eq!(started(&pass(&mut lab)), [("t0ui", &opus(&lab))]);
}

#[test]
fn gemini_takes_small_chores_when_the_team_saves() {
    let mut lab = lab();
    lab.team.dispatch.cost = CostPreference::Saving;
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    lab.add("coding", &gemini(), None);
    kind_task(
        &mut lab,
        "t0fix",
        "coding",
        sized(WorkKind::Chores, TaskSize::Small),
    );
    assert_eq!(started(&pass(&mut lab)), [("t0fix", &gemini())]);
}

#[test]
fn the_engine_a_task_asks_for_is_waited_for() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    running(&mut lab, "t0run", "coding", &codex());
    let mut docs = work(WorkKind::Docs);
    docs.engine = Some(WorkerEngine::Codex);
    kind_task(&mut lab, "t0cdx", "coding", docs);
    assert!(
        pass(&mut lab).starts.is_empty(),
        "Opus is free but not Codex"
    );
    assert_eq!(waiting(&lab, "t0cdx").reason, TeamWaitReason::WorkersBusy);
}

#[test]
fn a_large_task_goes_first_to_members_with_the_usage_it_needs() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &sonnet(&lab), None);
    // Opus is first in the role but has 20 % left: short of a large task's 25 %.
    lab.world.quota.insert(
        lab.opus,
        Standing {
            windows: vec![TeamQuotaReading {
                window: TeamQuotaWindow::Weekly,
                used_percent: Some(80),
                resets_at: Some(lab.world.now + jiff::SignedDuration::from_hours(48)),
                is_limited: false,
                observed_at: lab.world.now,
            }],
            limited: None,
            nearly_full: None,
        },
    );
    kind_task(
        &mut lab,
        "t0big",
        "coding",
        sized(WorkKind::Frontend, TaskSize::Large),
    );
    assert_eq!(started(&pass(&mut lab)), [("t0big", &sonnet(&lab))]);
    // A medium task needs 10 %: Opus, first in the order, scores best.
    kind_task(&mut lab, "t0mid", "coding", work(WorkKind::Frontend));
    lab.board.remove("t0big");
    assert_eq!(started(&pass(&mut lab)), [("t0mid", &opus(&lab))]);
}

#[test]
fn equal_scores_go_to_the_member_running_fewer_of_the_role_then_the_role_order() {
    let mut lab = lab();
    // Opus first but cheap, Sonnet second at medium cost: the cost part makes up the order
    // part, so the two score the same for medium work.
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &sonnet(&lab), None);
    lab.set_profile(&opus(&lab), &[WorkKind::Docs], Some(CostTier::Low));
    lab.set_profile(&sonnet(&lab), &[WorkKind::Docs], Some(CostTier::Medium));
    for member in &mut lab.role_mut("coding").members {
        member.concurrency = 1024;
    }
    lab.refresh();
    kind_task(&mut lab, "t0one", "coding", work(WorkKind::Docs));
    let plan = pass(&mut lab);
    assert_eq!(started(&plan), [("t0one", &opus(&lab))], "the role's order");
    let placement = lab.board.get("t0one").unwrap().job.place.clone().unwrap();
    assert!(
        placement
            .placement
            .unwrap()
            .factors
            .contains(&TeamPlacementFactor::OwnerOrder)
    );
    // Opus runs one of the role's tasks now (a thousandth of its room: no load to speak of).
    lab.board.get_mut("t0one").unwrap().job.state = TeamJobState::Working;
    kind_task(&mut lab, "t0two", "coding", work(WorkKind::Docs));
    assert_eq!(started(&pass(&mut lab)), [("t0two", &sonnet(&lab))]);
}

#[test]
fn tasks_without_a_kind_keep_the_old_order_with_agents_estimated() {
    let mut lab = lab();
    lab.add("coding", &sonnet(&lab), None);
    lab.add("coding", &codex(), None);
    // Sonnet has used 30 %: Codex, never limited, counts 20 % used.
    lab.world.quota.insert(
        lab.sonnet,
        Standing {
            windows: vec![TeamQuotaReading {
                window: TeamQuotaWindow::FiveHour,
                used_percent: Some(30),
                resets_at: Some(lab.world.now + jiff::SignedDuration::from_hours(2)),
                is_limited: false,
                observed_at: lab.world.now,
            }],
            limited: None,
            nearly_full: None,
        },
    );
    lab.queued("t0old", "coding", None, None);
    assert_eq!(started(&pass(&mut lab)), [("t0old", &codex())]);
    // Codex hit its limit three times this week: 50 % left by the estimate.
    lab.board.remove("t0old");
    let now = lab.world.now;
    let limits: Vec<AgentLimitRecord> = (1..=3)
        .map(|hours| AgentLimitRecord {
            agent: CODEX.into(),
            at: now - jiff::SignedDuration::from_hours(10 * hours),
            resets_at: Some(now - jiff::SignedDuration::from_hours(9 * hours)),
            window: None,
        })
        .collect();
    lab.world
        .headroom
        .insert(CODEX.into(), of_agent(&limits, now));
    lab.queued("t0new", "coding", None, None);
    assert_eq!(started(&pass(&mut lab)), [("t0new", &sonnet(&lab))]);
}

#[tokio::test(start_paused = true)]
async fn a_task_waits_up_to_twenty_minutes_for_a_member_able_to_do_its_kind() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    lab.add("coding", &opus(&lab), None);
    for member in &mut lab.role_mut("coding").members {
        member.concurrency = 1;
    }
    lab.refresh();
    running(&mut lab, "t0run", "coding", &codex());
    kind_task(&mut lab, "t0alg", "coding", work(WorkKind::Algorithm));
    lab.world.clock = Some(Instant::now());
    assert!(
        pass(&mut lab).starts.is_empty(),
        "Opus is free, but Codex can do it"
    );
    let waits = waiting(&lab, "t0alg");
    assert_eq!(waits.reason, TeamWaitReason::WorkersBusy);
    assert_eq!(waits.worker.unwrap().name, "Codex");
    assert_eq!(
        waits.until,
        Some(lab.world.now + jiff::SignedDuration::from_mins(20))
    );
    tokio::time::advance(Duration::from_secs(19 * 60)).await;
    lab.world.clock = Some(Instant::now());
    assert!(
        pass(&mut lab).starts.is_empty(),
        "still within twenty minutes"
    );
    tokio::time::advance(Duration::from_secs(60)).await;
    lab.world.clock = Some(Instant::now());
    assert_eq!(started(&pass(&mut lab)), [("t0alg", &opus(&lab))]);

    // A small one never waits.
    kind_task(
        &mut lab,
        "t0small",
        "coding",
        sized(WorkKind::Algorithm, TaskSize::Small),
    );
    lab.board.get_mut("t0alg").unwrap().job.state = TeamJobState::Done;
    assert_eq!(started(&pass(&mut lab)), [("t0small", &opus(&lab))]);
}

#[test]
fn a_handover_skips_members_who_cannot_do_the_kind_only_when_someone_can() {
    let handed = |with_codex: bool, kind: Option<WorkKind>| {
        let mut lab = lab();
        lab.add("coding", &sonnet(&lab), None);
        lab.add("coding", &opus(&lab), None);
        if with_codex {
            lab.add("coding", &codex(), None);
        }
        lab.world.folders = vec![super::super::super::dispatch::route_tests::folder(&[
            lab.lead, lab.sonnet, lab.opus,
        ])];
        let mut task = entry("t0wk", lab.lead, lab.sonnet, TeamJobState::Queued);
        task.job.helper_name = "Sonnet".into();
        task.job.place = Some(cm_proto::TeamJobPlace {
            team: super::super::super::dispatch::route_tests::TEAM.into(),
            role: Some("coding".into()),
            goal: None,
            progress: None,
            handovers: 0,
            is_legacy: false,
            work: kind.map(work),
            placement: None,
            flow: cm_proto::TeamJobFlow::default(),
        });
        lab.board.insert(task);
        // Sonnet reached its weekly limit: the task goes on with the next member.
        lab.world.quota.insert(
            lab.sonnet,
            Standing {
                windows: Vec::new(),
                limited: Some((
                    TeamQuotaWindow::Weekly,
                    lab.world.now + jiff::SignedDuration::from_hours(100),
                )),
                nearly_full: None,
            },
        );
        let plan = pass(&mut lab);
        plan.starts[0].worker.clone()
    };
    assert_eq!(
        handed(true, Some(WorkKind::Algorithm)),
        codex(),
        "Opus cannot"
    );
    let opus_key = |with_codex, kind| match handed(with_codex, kind) {
        WorkerKey::Account(_) => "an account",
        WorkerKey::Agent(_) => "an agent",
    };
    assert_eq!(
        opus_key(false, Some(WorkKind::Algorithm)),
        "an account",
        "nobody can"
    );
    assert_eq!(opus_key(true, None), "an account", "no kind: the next one");
}

#[test]
fn a_team_runs_at_most_its_cap() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    lab.team.dispatch.max_running = Some(1);
    lab.refresh();
    running(&mut lab, "t0run", "coding", &codex());
    kind_task(&mut lab, "t0next", "coding", work(WorkKind::Docs));
    assert!(pass(&mut lab).starts.is_empty());
    assert_eq!(waiting(&lab, "t0next").reason, TeamWaitReason::TeamFull);
    lab.team.dispatch.max_running = Some(2);
    lab.refresh();
    assert_eq!(started(&pass(&mut lab)), [("t0next", &opus(&lab))]);
}

#[test]
fn a_task_waiting_for_the_person_never_starts() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.queued(
        "t0card",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::NeedsOwner,
            "coding",
            Some(WorkKind::Algorithm),
        )),
    );
    assert!(pass(&mut lab).starts.is_empty());
    assert_eq!(waiting(&lab, "t0card").reason, TeamWaitReason::NeedsOwner);
    // Even in a role the team does not have yet.
    lab.queued(
        "t0role",
        "nope",
        None,
        Some(placement(TeamFallbackStep::NeedsOwner, "nope", None)),
    );
    pass(&mut lab);
    assert_eq!(waiting(&lab, "t0role").reason, TeamWaitReason::NeedsOwner);
}

fn pinned_to(lab: &Lab, worker: &WorkerKey) -> TeamPlacement {
    TeamPlacement {
        worker: Some(TeamMemberName {
            worker: worker.into(),
            name: lab.name(worker),
        }),
        is_pinned: true,
        ..placement(TeamFallbackStep::Owner, "coding", Some(WorkKind::Docs))
    }
}

#[test]
fn a_pinned_task_waits_only_for_its_member_and_loses_the_pin_when_it_leaves() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    for member in &mut lab.role_mut("coding").members {
        member.concurrency = 1;
    }
    lab.refresh();
    running(&mut lab, "t0run", "coding", &codex());
    let pin = pinned_to(&lab, &codex());
    lab.queued("t0pin", "coding", Some(work(WorkKind::Docs)), Some(pin));
    assert!(
        pass(&mut lab).starts.is_empty(),
        "Opus is free and good at nothing less"
    );
    let waits = waiting(&lab, "t0pin");
    assert_eq!(waits.reason, TeamWaitReason::WorkersBusy);
    assert_eq!(waits.worker.unwrap().name, "Codex");
    // Paused by the person: it waits for it all the same.
    lab.board.remove("t0run");
    lab.world.held.insert(codex());
    assert!(pass(&mut lab).starts.is_empty());
    assert_eq!(waiting(&lab, "t0pin").worker.unwrap().name, "Codex");
    // Codex leaves the role: the pin goes, and Opus takes it.
    lab.world.held.clear();
    lab.role_mut("coding")
        .members
        .retain(|member| member.name != "Codex");
    lab.refresh();
    let plan = pass(&mut lab);
    assert_eq!(plan.unpinned.len(), 1);
    assert_eq!(plan.unpinned[0].1.name, "Codex");
    assert_eq!(started(&plan), [("t0pin", &opus(&lab))]);
    let placement = lab.board.get("t0pin").unwrap().job.place.clone().unwrap();
    let placement = placement.placement.unwrap();
    assert!(!placement.is_pinned);
    assert_eq!(
        placement.step,
        TeamFallbackStep::Role,
        "placed by Claude Manager again"
    );
}

fn borrowed(lab: &mut Lab, id: &str, kind: WorkKind) {
    lab.queued(
        id,
        "product",
        Some(work(kind)),
        Some(placement(TeamFallbackStep::Borrowed, "product", Some(kind))),
    );
}

#[test]
fn a_borrowed_task_goes_only_to_members_able_to_do_it_after_the_roles_own_work() {
    let mut lab = lab();
    lab.add("product", &sonnet(&lab), Some("claude-sonnet-4-5"));
    lab.add("product", &opus(&lab), None);
    for member in &mut lab.role_mut("product").members {
        member.concurrency = 1;
    }
    lab.refresh();
    // Lent for UI design, queued before the role's own planning: the own task goes first.
    borrowed(&mut lab, "t0lent", WorkKind::UiDesign);
    lab.board.get_mut("t0lent").unwrap().job.rank = -10;
    lab.queued(
        "t0own",
        "product",
        Some(work(WorkKind::Planning)),
        Some(placement(
            TeamFallbackStep::Role,
            "product",
            Some(WorkKind::Planning),
        )),
    );
    lab.board.get_mut("t0own").unwrap().job.rank = 10;
    let plan = pass(&mut lab);
    assert_eq!(plan.starts[0].job, "t0own");
    assert_eq!(
        started(&plan)
            .iter()
            .find(|(id, _)| *id == "t0lent")
            .map(|(_, worker)| (*worker).clone()),
        Some(opus(&lab)),
        "never Sonnet, who cannot do UI design"
    );
    // With Opus busy, it waits for Opus rather than go to Sonnet.
    let mut lab2 = lab;
    lab2.board.get_mut("t0lent").unwrap().job.state = TeamJobState::Queued;
    lab2.board.get_mut("t0lent").unwrap().job.helper = None;
    lab2.board.get_mut("t0own").unwrap().job.state = TeamJobState::Done;
    let key = opus(&lab2);
    running(&mut lab2, "t0busy", "product", &key);
    assert!(pass(&mut lab2).starts.is_empty());
}

#[test]
fn an_urgent_task_pauses_a_borrowed_one_first() {
    let mut lab = lab();
    lab.add("product", &opus(&lab), None);
    lab.refresh();
    let wish = || tokio::sync::watch::channel(super::super::super::board::Wish::Run).0;
    for (id, is_borrowed, priority) in [
        ("t0low", false, TeamPriority::Low),
        ("t0lent", true, TeamPriority::Normal),
    ] {
        let key = opus(&lab);
        running(&mut lab, id, "product", &key);
        let entry = lab.board.get_mut(id).unwrap();
        entry.wish = Some(wish());
        entry.job.priority = priority;
        if is_borrowed {
            entry.job.place.as_mut().unwrap().placement = Some(placement(
                TeamFallbackStep::Borrowed,
                "product",
                Some(WorkKind::UiDesign),
            ));
        }
    }
    for member in &mut lab.role_mut("product").members {
        member.concurrency = 2;
    }
    lab.refresh();
    kind_task(&mut lab, "t0hot", "product", work(WorkKind::Planning));
    lab.board.get_mut("t0hot").unwrap().job.priority = TeamPriority::Urgent;
    let plan = pass(&mut lab);
    assert_eq!(plan.yields, [("t0lent".to_owned(), "t0hot".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn a_task_in_a_role_nobody_can_take_it_in_is_routed_again_after_ten_minutes() {
    let mut lab = lab();
    lab.world.clock = Some(Instant::now());
    kind_task(&mut lab, "t0empty", "coding", work(WorkKind::Algorithm));
    // Members that never fit: the task asks for Gemini, the role has Opus.
    lab.add("testing", &opus(&lab), None);
    let mut gem = work(WorkKind::Testing);
    gem.engine = Some(WorkerEngine::Gemini);
    kind_task(&mut lab, "t0unfit", "testing", gem);
    // The person placed one; another is pinned (to a member that is not there).
    let owner = placement(TeamFallbackStep::Owner, "coding", Some(WorkKind::Algorithm));
    lab.queued(
        "t0owner",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(owner),
    );
    let plan = pass(&mut lab);
    assert!(plan.reroute.is_empty());
    for id in ["t0empty", "t0unfit"] {
        let waits = waiting(&lab, id);
        assert_eq!(waits.reason, TeamWaitReason::RoleEmpty, "{id}");
        assert_eq!(
            waits.until,
            Some(lab.world.now + jiff::SignedDuration::from_mins(10))
        );
    }
    assert_eq!(
        waiting(&lab, "t0owner").reason,
        TeamWaitReason::NoEligibleWorker,
        "the person's stays"
    );
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    lab.world.clock = Some(Instant::now());
    assert!(pass(&mut lab).reroute.is_empty());
    tokio::time::advance(Duration::from_secs(60)).await;
    lab.world.clock = Some(Instant::now());
    let mut due = pass(&mut lab).reroute;
    due.sort();
    assert_eq!(due, ["t0empty", "t0unfit"]);

    // A paused member is still a member: no reroute.
    let mut lab = super::super::super::dispatch::route_tests::lab();
    lab.add("coding", &opus(&lab), None);
    lab.world.held.insert(opus(&lab));
    kind_task(&mut lab, "t0held", "coding", work(WorkKind::Docs));
    pass(&mut lab);
    assert_eq!(
        waiting(&lab, "t0held").reason,
        TeamWaitReason::WorkerResting
    );

    // A borrowed task whose role has nobody able to do it any more.
    let mut lab = super::super::super::dispatch::route_tests::lab();
    lab.add("product", &sonnet(&lab), Some("claude-sonnet-4-5"));
    borrowed(&mut lab, "t0lent", WorkKind::UiDesign);
    pass(&mut lab);
    assert_eq!(waiting(&lab, "t0lent").reason, TeamWaitReason::RoleEmpty);
}

#[test]
fn a_task_routed_again_with_its_work_is_handed_over_for_that_reason() {
    let mut lab = lab();
    lab.add("architecture", &opus(&lab), None);
    // Sonnet worked on it in another role; it was routed here and left Sonnet.
    let mut task = entry("t0moved", lab.lead, lab.sonnet, TeamJobState::Queued);
    task.job.helper = None;
    task.job.helper_name = "Sonnet".into();
    task.avoid = Some(sonnet(&lab));
    task.avoid_cause = Some(cm_proto::TeamHandoverCause::Rerouted);
    task.job.place = Some(cm_proto::TeamJobPlace {
        team: super::super::super::dispatch::route_tests::TEAM.into(),
        role: Some("architecture".into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: Some(work(WorkKind::Architecture)),
        placement: Some(placement(
            TeamFallbackStep::Role,
            "architecture",
            Some(WorkKind::Architecture),
        )),
        flow: cm_proto::TeamJobFlow::default(),
    });
    lab.board.insert(task);
    let plan = pass(&mut lab);
    assert_eq!(started(&plan), [("t0moved", &opus(&lab))]);
    let handover = plan.starts[0].handover.as_ref().unwrap();
    assert_eq!(handover.cause, Some(cm_proto::TeamHandoverCause::Rerouted));
    assert_eq!(handover.from.helper, Some(lab.sonnet));
    assert!(
        !plan.starts[0].is_fresh,
        "account to account: its conversation goes on"
    );
}

#[test]
fn a_member_the_person_hands_a_task_to_takes_it_first_until_it_starts() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    lab.add("coding", &opus(&lab), None);
    let chosen = TeamPlacement {
        worker: Some(TeamMemberName {
            worker: (&opus(&lab)).into(),
            name: "Opus".into(),
        }),
        ..placement(TeamFallbackStep::Owner, "coding", Some(WorkKind::Algorithm))
    };
    lab.queued(
        "t0mine",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(chosen),
    );
    assert_eq!(
        started(&pass(&mut lab)),
        [("t0mine", &opus(&lab))],
        "Codex scores better, but the person chose Opus"
    );
}

fn used(lab: &Lab, percent: u8) -> Standing {
    Standing {
        windows: vec![TeamQuotaReading {
            window: TeamQuotaWindow::Weekly,
            used_percent: Some(percent),
            resets_at: Some(lab.world.now + jiff::SignedDuration::from_hours(48)),
            is_limited: false,
            observed_at: lab.world.now,
        }],
        limited: None,
        nearly_full: None,
    }
}

#[test]
fn a_free_member_able_to_do_the_kind_takes_it_even_when_a_free_one_scores_higher() {
    let mut lab = lab();
    // Codex comes first and costs less; Opus, at half its usage, can do frontend work.
    lab.add("coding", &codex(), None);
    lab.add("coding", &opus(&lab), None);
    lab.world.quota.insert(lab.opus, used(&lab, 50));
    kind_task(&mut lab, "t0ui", "coding", work(WorkKind::Frontend));
    let plan = pass(&mut lab);
    assert_eq!(
        started(&plan),
        [("t0ui", &opus(&lab))],
        "no wait for Opus, who is free"
    );
}

#[test]
fn eligibility_naming_only_a_member_who_left_lets_the_others_take_it() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    kind_task(&mut lab, "t0named", "coding", work(WorkKind::Frontend));
    lab.board.get_mut("t0named").unwrap().job.eligibility = cm_proto::TeamEligibility {
        accounts: vec![lab.sonnet],
        ..cm_proto::TeamEligibility::default()
    };
    assert_eq!(started(&pass(&mut lab)), [("t0named", &opus(&lab))]);
}

/// A task of `role` Opus worked on and that waits to go on, describing `work`.
fn worked_by_opus(lab: &mut Lab, id: &str, role: &str, work: TeamWork, step: TeamFallbackStep) {
    let mut task = entry(id, lab.lead, lab.opus, TeamJobState::ChangesRequested);
    task.job.helper_name = "Opus".into();
    let kind = work.kind;
    task.job.place = Some(cm_proto::TeamJobPlace {
        team: super::super::super::dispatch::route_tests::TEAM.into(),
        role: Some(role.into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: Some(work),
        placement: Some(placement(step, role, kind)),
        flow: cm_proto::TeamJobFlow::default(),
    });
    lab.board.insert(task);
}

#[test]
fn a_member_that_no_longer_fits_its_task_leaves_it() {
    // A lent task whose member lost the kind: nobody in the role can do it any more.
    let mut lab = lab();
    lab.add("product", &opus(&lab), None);
    lab.set_profile(&opus(&lab), &[WorkKind::Docs], None);
    worked_by_opus(
        &mut lab,
        "t0lent",
        "product",
        work(WorkKind::UiDesign),
        TeamFallbackStep::Borrowed,
    );
    pass(&mut lab);
    assert_eq!(waiting(&lab, "t0lent").reason, TeamWaitReason::RoleEmpty);

    // An engine asked for after it ran: Codex goes on with it.
    let mut lab = super::super::super::dispatch::route_tests::lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    let mut asked = work(WorkKind::Frontend);
    asked.engine = Some(WorkerEngine::Codex);
    worked_by_opus(&mut lab, "t0eng", "coding", asked, TeamFallbackStep::Role);
    let plan = pass(&mut lab);
    assert_eq!(started(&plan), [("t0eng", &codex())]);
    assert_eq!(
        plan.starts[0].handover.as_ref().unwrap().from.helper,
        Some(lab.opus)
    );
}

#[tokio::test(start_paused = true)]
async fn a_lent_task_that_does_not_start_for_half_an_hour_is_routed_again() {
    let mut lab = lab();
    lab.add("product", &opus(&lab), None);
    let key = opus(&lab);
    running(&mut lab, "t0busy", "product", &key);
    borrowed(&mut lab, "t0lent", WorkKind::UiDesign);
    lab.world.clock = Some(Instant::now());
    assert!(pass(&mut lab).reroute.is_empty());
    assert_eq!(waiting(&lab, "t0lent").reason, TeamWaitReason::WorkersBusy);
    tokio::time::advance(Duration::from_secs(29 * 60)).await;
    lab.world.clock = Some(Instant::now());
    assert!(pass(&mut lab).reroute.is_empty());
    tokio::time::advance(Duration::from_secs(60)).await;
    lab.world.clock = Some(Instant::now());
    assert_eq!(pass(&mut lab).reroute, ["t0lent"]);
}

#[test]
fn an_urgent_task_in_a_full_team_pauses_the_teams_borrowed_or_lowest_task() {
    let mut lab = lab();
    lab.add("product", &opus(&lab), None);
    lab.add("coding", &sonnet(&lab), None);
    lab.team.dispatch.max_running = Some(2);
    lab.refresh();
    let wish = || tokio::sync::watch::channel(super::super::super::board::Wish::Run).0;
    for (id, role, key, is_borrowed, priority) in [
        ("t0low", "coding", sonnet(&lab), false, TeamPriority::Low),
        ("t0lent", "product", opus(&lab), true, TeamPriority::Normal),
    ] {
        running(&mut lab, id, role, &key);
        let entry = lab.board.get_mut(id).unwrap();
        entry.wish = Some(wish());
        entry.job.priority = priority;
        if is_borrowed {
            entry.job.place.as_mut().unwrap().placement = Some(placement(
                TeamFallbackStep::Borrowed,
                role,
                Some(WorkKind::UiDesign),
            ));
        }
    }
    kind_task(&mut lab, "t0hot", "coding", work(WorkKind::Frontend));
    lab.board.get_mut("t0hot").unwrap().job.priority = TeamPriority::Urgent;
    let plan = pass(&mut lab);
    assert_eq!(plan.yields, [("t0lent".to_owned(), "t0hot".to_owned())]);
    let waits = waiting(&lab, "t0hot");
    assert_eq!(waits.reason, TeamWaitReason::TeamFull);
    assert_eq!(waits.jobs, ["t0lent"]);
    // Without a borrowed one, the lowest priority pauses.
    lab.board.remove("t0lent");
    lab.board.get_mut("t0hot").unwrap().job.waiting = None;
    let mut normal = entry("t0mid", lab.lead, lab.opus, TeamJobState::Working);
    normal.job.place = lab.board.get("t0low").unwrap().job.place.clone();
    normal.wish = Some(wish());
    lab.board.insert(normal);
    let plan = pass(&mut lab);
    assert_eq!(plan.yields, [("t0low".to_owned(), "t0hot".to_owned())]);
}

#[tokio::test(start_paused = true)]
async fn the_wait_for_a_member_able_to_do_the_kind_counts_only_while_the_task_could_start() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    lab.add("coding", &opus(&lab), None);
    running(&mut lab, "t0run", "coding", &codex());
    kind_task(&mut lab, "t0alg", "coding", work(WorkKind::Algorithm));
    lab.world.clock = Some(Instant::now());
    pass(&mut lab);
    assert_eq!(waiting(&lab, "t0alg").reason, TeamWaitReason::WorkersBusy);
    // The factory is off for a quarter of an hour.
    tokio::time::advance(Duration::from_secs(15 * 60)).await;
    lab.world.clock = Some(Instant::now());
    lab.team.factory_running = false;
    lab.refresh();
    pass(&mut lab);
    assert_eq!(waiting(&lab, "t0alg").reason, TeamWaitReason::FactoryPaused);
    tokio::time::advance(Duration::from_secs(10 * 60)).await;
    lab.world.clock = Some(Instant::now());
    lab.team.factory_running = true;
    lab.refresh();
    assert!(
        pass(&mut lab).starts.is_empty(),
        "twenty minutes from now on, not from before"
    );
    assert_eq!(
        waiting(&lab, "t0alg").until,
        Some(lab.world.now + jiff::SignedDuration::from_mins(20))
    );
}
