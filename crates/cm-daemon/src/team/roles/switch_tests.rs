use std::collections::BTreeSet;

use cm_model::InstanceId;
use cm_proto::{TeamHandoverCause, TeamJobState};
use jiff::{SignedDuration, Timestamp};

use super::*;
use crate::team::scheduler::roles::MemberSlot;

fn role(members: &[WorkerKey]) -> RoleView {
    RoleView {
        members: members
            .iter()
            .map(|key| MemberSlot {
                key: key.clone(),
                name: format!("{key:?}"),
                concurrency: 1,
                model: None,
            })
            .collect(),
        five_hour_switches: false,
        failures_switch: true,
        failures_before_switch: 3,
        model: None,
    }
}

fn facts<'a>(
    recovery: &'a Recovery,
    worker: &'a WorkerKey,
    role: &'a RoleView,
    failed: &'a BTreeSet<WorkerKey>,
) -> RunFacts<'a> {
    RunFacts {
        state: TeamJobState::Failed,
        note: None,
        recovery,
        worker,
        role,
        failed,
        agent_reset: None,
        now: Timestamp::UNIX_EPOCH,
    }
}

#[test]
fn failures_move_the_task_on_until_every_member_failed() {
    let (work, home) = (
        WorkerKey::Account(InstanceId::generate()),
        WorkerKey::Account(InstanceId::generate()),
    );
    let role = role(&[work.clone(), home.clone()]);
    let gave_up = Recovery::GiveUp(Note::GaveUp {
        attempts: 3,
        reason: "fetch failed".into(),
    });
    let none = BTreeSet::new();
    assert_eq!(
        switch_after_run(&facts(&gave_up, &work, &role, &none)),
        Some(TeamHandoverCause::Failures)
    );
    // Home failed too, after Work: nobody is left, so it fails.
    let failed = BTreeSet::from([work.clone()]);
    assert_eq!(
        switch_after_run(&facts(&gave_up, &home, &role, &failed)),
        None
    );
    // A role that does not switch on failures fails at once.
    let mut staying = role.clone();
    staying.failures_switch = false;
    assert_eq!(
        switch_after_run(&facts(&gave_up, &work, &staying, &none)),
        None
    );
    // Tries on one member follow the team's number.
    assert_eq!(tries_on_member(&role), 2);
    assert_eq!(
        tries_on_member(&staying),
        crate::team::recovery::MAX_RETRIES
    );
}

#[test]
fn an_agents_limit_waits_only_when_it_resets_within_five_hours() {
    let codex = WorkerKey::Agent("a0001".into());
    let other = WorkerKey::Agent("a0002".into());
    let role = role(&[codex.clone(), other]);
    let limited = Recovery::Limited {
        reset: Some("in 2 hours".into()),
        window: None,
    };
    let none = BTreeSet::new();
    let mut near = facts(&limited, &codex, &role, &none);
    near.agent_reset = Some(Timestamp::UNIX_EPOCH + SignedDuration::from_hours(2));
    assert_eq!(switch_after_run(&near), None);
    let mut far = facts(&limited, &codex, &role, &none);
    far.agent_reset = Some(Timestamp::UNIX_EPOCH + SignedDuration::from_hours(30));
    assert_eq!(switch_after_run(&far), Some(TeamHandoverCause::WeeklyLimit));
    // Not said: it moves on.
    let unknown = facts(&limited, &codex, &role, &none);
    assert_eq!(
        switch_after_run(&unknown),
        Some(TeamHandoverCause::WeeklyLimit)
    );
    // A role that switches on 5-hour limits moves on from a near one too.
    let mut switching = role.clone();
    switching.five_hour_switches = true;
    let mut near = facts(&limited, &codex, &switching, &none);
    near.agent_reset = Some(Timestamp::UNIX_EPOCH + SignedDuration::from_hours(2));
    assert_eq!(
        switch_after_run(&near),
        Some(TeamHandoverCause::FiveHourLimit)
    );
}

#[test]
fn an_ended_sign_in_moves_the_task_at_once() {
    let work = WorkerKey::Account(InstanceId::generate());
    let role = role(std::slice::from_ref(&work));
    let note = Note::SignedOut {
        helper: "Work".into(),
    };
    let none = BTreeSet::new();
    let mut ended = facts(&Recovery::Keep, &work, &role, &none);
    ended.note = Some(&note);
    assert_eq!(
        switch_after_run(&ended),
        Some(TeamHandoverCause::SignInEnded)
    );
}

#[test]
fn tries_on_a_member_start_again_after_a_handover() {
    use cm_proto::{TeamHistoryEntry, TeamReassigned, TeamRetry, TeamSpeaker, TeamWorker};
    let retry = || {
        TeamHistoryEntry::Retry(TeamRetry {
            by: None,
            at: Timestamp::UNIX_EPOCH,
        })
    };
    let moved = TeamHistoryEntry::Reassigned(TeamReassigned {
        by: TeamSpeaker::Leader,
        from: TeamWorker {
            helper: None,
            agent: Some("a0001".into()),
            name: "Codex".into(),
        },
        context_lost: true,
        cause: Some(TeamHandoverCause::Failures),
        to: None,
        at: Timestamp::UNIX_EPOCH,
    });
    let entries = [retry(), retry(), moved, retry()];
    assert_eq!(member_tries(&entries), (1, 0));
    assert_eq!(
        crate::team::recovery::automatic_tries(&entries),
        (3, 0),
        "the old count goes on across it"
    );
}
