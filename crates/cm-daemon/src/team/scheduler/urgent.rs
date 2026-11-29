//! Which running task pauses so that an urgent task of a role can start: only one a member
//! that could take the urgent task works on, and only when that member could then run it, and
//! the team may still start a run this minute. Pausing anything else would free nothing the
//! urgent task can use, and the paused task would start again on its own member at once. A
//! task lent to the role goes before the role's own (`docs/team-dispatch.md`〈借調〉).

use std::collections::HashMap;

use cm_proto::{TeamJobState, TeamPriority};
use jiff::Timestamp;

use super::super::board::Board;
use super::super::finish::worker_key;
use super::super::roles::place::QueueKey;
use super::plan::World;
use super::roles::MemberSlot;
use super::tally::{Tally, room_of};

/// The running task urgent task `urgent` takes the place of, among the tasks of `candidates`
/// (the members that could take it but have no room): of a lower priority, working, one lent
/// to its role first, then the lowest priority, then the one that started last, then the id.
/// None while another task already yields to it.
pub(super) fn victim(
    board: &Board,
    world: &World,
    tally: &Tally,
    urgent: &str,
    candidates: &[MemberSlot],
    starts_left: &HashMap<QueueKey, usize>,
) -> Option<String> {
    if !tally.yielding_to(urgent).is_empty() {
        return None;
    }
    let (team, role) = board
        .get(urgent)?
        .role()
        .map(|(team, role)| (team.to_owned(), role.to_owned()))?;
    let queue = QueueKey::Team(team.clone());
    if starts_left.get(&queue).copied().unwrap_or(0) == 0 {
        return None;
    }
    let mut running: Vec<(bool, TeamPriority, Option<Timestamp>, String, &MemberSlot)> = board
        .entries()
        .filter(|entry| {
            entry.job.state == TeamJobState::Working
                && entry.wish.is_some()
                && entry.yielding_to.is_none()
                && entry.job.priority > TeamPriority::Urgent
        })
        .filter_map(|entry| {
            let worker = worker_key(entry)?;
            let member = candidates.iter().find(|member| member.key == worker)?;
            Some((
                super::roles::is_borrowed(entry),
                entry.job.priority,
                entry.job.run_started_at,
                entry.job.id.clone(),
                member,
            ))
        })
        .collect();
    running.sort_by(|first, second| {
        second
            .0
            .cmp(&first.0)
            .then_with(|| second.1.cmp(&first.1))
            .then_with(|| second.2.cmp(&first.2))
            .then_with(|| first.3.cmp(&second.3))
    });
    running
        .into_iter()
        .find(|(_, _, _, id, member)| {
            let room = room_of(world, &member.key);
            tally
                .may_run_role(&team, &role, member, &room, board.get(id))
                .is_ok()
        })
        .map(|(_, _, _, id, _)| id)
}

/// The running task of its team urgent task `urgent` takes the place of while the team runs
/// as many tasks as its `maxRunning` allows, so the cap holds: working and of a lower priority,
/// one lent to a role first, then the lowest priority, then the one that started last, then
/// the id. None while another task already yields to it.
pub(super) fn team_victim(
    board: &Board,
    tally: &Tally,
    urgent: &str,
    starts_left: &HashMap<QueueKey, usize>,
) -> Option<String> {
    if !tally.yielding_to(urgent).is_empty() {
        return None;
    }
    let (team, _) = board.get(urgent)?.role()?;
    if starts_left
        .get(&QueueKey::Team(team.to_owned()))
        .copied()
        .unwrap_or(0)
        == 0
    {
        return None;
    }
    board
        .entries()
        .filter(|entry| {
            entry.job.state == TeamJobState::Working
                && entry.wish.is_some()
                && entry.yielding_to.is_none()
                && entry.job.priority > TeamPriority::Urgent
                && entry.role().is_some_and(|(owner, _)| owner == team)
        })
        .max_by(|first, second| {
            super::roles::is_borrowed(first)
                .cmp(&super::roles::is_borrowed(second))
                .then_with(|| first.job.priority.cmp(&second.job.priority))
                .then_with(|| first.job.run_started_at.cmp(&second.job.run_started_at))
                .then_with(|| second.job.id.cmp(&first.job.id))
        })
        .map(|entry| entry.job.id.clone())
}
