//! Phase 2 in a scheduling pass, without a daemon (`docs/team-dispatch.md`〈範圍鎖〉〈逐級升級〉):
//! area locks, dependencies that wait to be merged, and who takes over an escalated task.
#![cfg(unix)]

use cm_proto::{
    CostTier, TeamHandoverCause, TeamJobState, TeamMergeItem, TeamMergeState, TeamWaitReason,
    TeamWork, WorkKind,
};
use jiff::Timestamp;

use super::super::super::dispatch::route_tests::{CODEX, Lab, codex, gemini, lab, work};
use super::super::plan::{Plan, WorkerKey, plan};

fn pass(lab: &mut Lab) -> Plan {
    plan(&mut lab.board, &lab.world)
}

fn started(plan: &Plan) -> Vec<&str> {
    plan.starts
        .iter()
        .map(|planned| planned.job.as_str())
        .collect()
}

fn waiting(lab: &Lab, id: &str) -> Option<cm_proto::TeamWaiting> {
    lab.board
        .get(id)
        .and_then(|entry| entry.job.waiting.clone())
}

fn with_areas(areas: &[&str]) -> TeamWork {
    TeamWork {
        areas: areas.iter().map(|area| (*area).to_owned()).collect(),
        // Small: it never waits for the member best at it.
        size: Some(cm_proto::TaskSize::Small),
        ..work(WorkKind::Backend)
    }
}

fn merge(state: TeamMergeState) -> TeamMergeItem {
    TeamMergeItem {
        job: "t0001".into(),
        state,
        commit: "a".repeat(40),
        queued_at: Timestamp::UNIX_EPOCH,
        at: Timestamp::UNIX_EPOCH,
        conflict_files: Vec::new(),
        integration_job: None,
        rounds: 0,
        merge_commit: None,
        note: None,
    }
}

fn opus(lab: &Lab) -> WorkerKey {
    WorkerKey::Account(lab.opus)
}

#[test]
fn a_task_waits_on_the_areas_it_needs_until_their_holder_is_merged() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    lab.queued("t0001", "coding", Some(with_areas(&["src/codec"])), None);
    lab.queued(
        "t0002",
        "coding",
        Some(with_areas(&["src/codec/mp4"])),
        None,
    );
    lab.queued("t0003", "coding", Some(with_areas(&["src/ui"])), None);
    let plan = pass(&mut lab);
    assert_eq!(
        started(&plan),
        ["t0001", "t0003"],
        "the first starts and holds src/codec"
    );
    let waits = waiting(&lab, "t0002").unwrap();
    assert_eq!(waits.reason, TeamWaitReason::AreaLocked);
    assert_eq!(waits.jobs, ["t0001"]);

    // A reported and was accepted: it holds its areas until it is merged.
    let accept = |lab: &mut Lab, state| {
        let entry = lab.board.get_mut("t0001").unwrap();
        entry.job.state = TeamJobState::Done;
        entry.job.worktree = "/Users/me/repo/.claude/worktrees/cm-opus-t0001".into();
        entry.job.place.as_mut().unwrap().flow.merge = Some(merge(state));
    };
    accept(&mut lab, TeamMergeState::Queued);
    lab.board.get_mut("t0003").unwrap().job.state = TeamJobState::Done;
    assert!(started(&pass(&mut lab)).is_empty());
    assert_eq!(
        waiting(&lab, "t0002").unwrap().reason,
        TeamWaitReason::AreaLocked
    );
    accept(&mut lab, TeamMergeState::Merged);
    assert_eq!(started(&pass(&mut lab)), ["t0002"], "merged: B starts");
}

#[test]
fn a_dependency_counts_once_it_is_merged() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.queued("t0001", "coding", Some(work(WorkKind::Backend)), None);
    lab.queued("t0002", "coding", Some(work(WorkKind::Backend)), None);
    lab.board.get_mut("t0002").unwrap().job.depends_on = vec!["t0001".into()];
    {
        let entry = lab.board.get_mut("t0001").unwrap();
        entry.job.state = TeamJobState::Done;
        entry.job.place.as_mut().unwrap().flow.merge = Some(merge(TeamMergeState::Conflict));
    }
    assert!(started(&pass(&mut lab)).is_empty());
    let waits = waiting(&lab, "t0002").unwrap();
    assert_eq!(waits.reason, TeamWaitReason::Dependencies);
    assert_eq!(waits.jobs, ["t0001"]);
    lab.board
        .get_mut("t0001")
        .unwrap()
        .job
        .place
        .as_mut()
        .unwrap()
        .flow
        .merge = Some(merge(TeamMergeState::Merged));
    assert_eq!(started(&pass(&mut lab)), ["t0002"]);
    // Accepted without a goal (no merge item): done as before.
    lab.queued("t0003", "coding", Some(work(WorkKind::Backend)), None);
    lab.board.get_mut("t0003").unwrap().job.depends_on = vec!["t0004".into()];
    lab.queued("t0004", "coding", None, None);
    lab.board.get_mut("t0004").unwrap().job.state = TeamJobState::Done;
    lab.board.get_mut("t0002").unwrap().job.state = TeamJobState::Done;
    assert_eq!(started(&pass(&mut lab)), ["t0003"]);
}

/// A task sent back too often, moved off `from` by escalation.
fn escalated(lab: &mut Lab, from: &WorkerKey) {
    lab.queued("t0001", "coding", Some(work(WorkKind::Backend)), None);
    let entry = lab.board.get_mut("t0001").unwrap();
    entry.job.state = TeamJobState::ChangesRequested;
    entry.job.worktree = "/Users/me/repo/.claude/worktrees/cm-x-t0001".into();
    entry.job.branch = "cm/x/t0001".into();
    entry.base = "abc".into();
    match from {
        WorkerKey::Account(account) => entry.job.helper = Some(*account),
        WorkerKey::Agent(agent) => entry.job.agent = Some(agent.clone()),
    }
    entry.avoid = Some(from.clone());
    entry.avoid_cause = Some(TeamHandoverCause::Escalated);
}

#[test]
fn an_escalated_task_goes_to_a_higher_tier_first_then_another_engine() {
    let mut lab = lab();
    let sonnet = WorkerKey::Account(lab.sonnet);
    lab.add("coding", &sonnet, None);
    lab.add("coding", &gemini(), None);
    lab.add("coding", &codex(), None);
    lab.add("coding", &opus(&lab), None);
    lab.set_profile(&sonnet, &[WorkKind::Backend], Some(CostTier::Medium));
    lab.set_profile(&codex(), &[WorkKind::Backend], Some(CostTier::Medium));
    lab.set_profile(&gemini(), &[WorkKind::Backend], Some(CostTier::Low));
    lab.set_profile(&opus(&lab), &[WorkKind::Backend], Some(CostTier::High));
    escalated(&mut lab, &sonnet);
    let plan = pass(&mut lab);
    assert_eq!(plan.starts.len(), 1);
    assert_eq!(
        plan.starts[0].worker,
        opus(&lab),
        "a higher cost tier first"
    );
    let handover = plan.starts[0].handover.clone().unwrap();
    assert_eq!(handover.cause, Some(TeamHandoverCause::Escalated));

    // Without a higher tier: another engine before the same one.
    let mut lab = self::lab();
    let sonnet = WorkerKey::Account(lab.sonnet);
    lab.add("coding", &sonnet, None);
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    for worker in [sonnet.clone(), opus(&lab), codex()] {
        lab.set_profile(&worker, &[WorkKind::Backend], Some(CostTier::Medium));
    }
    escalated(&mut lab, &sonnet);
    let plan = pass(&mut lab);
    assert_eq!(plan.starts[0].worker, codex(), "another engine");
}

#[test]
fn an_escalated_task_waits_for_the_others_rather_than_go_back() {
    let mut lab = lab();
    let sonnet = WorkerKey::Account(lab.sonnet);
    lab.add("coding", &sonnet, None);
    lab.add("coding", &codex(), None);
    escalated(&mut lab, &sonnet);
    // Codex is busy with another task of the role.
    let mut busy = super::super::super::board::tests::entry(
        "t0009",
        lab.lead,
        lab.lead,
        TeamJobState::Working,
    );
    busy.job.helper = None;
    busy.job.agent = Some(CODEX.into());
    busy.job.place = lab.board.get("t0001").unwrap().job.place.clone();
    lab.board.insert(busy);
    assert!(started(&pass(&mut lab)).is_empty(), "it waits for Codex");
    // Nobody else in the role fits it any more: it goes back.
    lab.role_mut("coding")
        .members
        .retain(|member| member.name != "Codex");
    lab.refresh();
    let plan = pass(&mut lab);
    assert_eq!(plan.starts[0].worker, sonnet);
}
