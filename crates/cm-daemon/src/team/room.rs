//! Whether a task may start or go on: what its main account and its helper may still take
//! on at once (`docs/delegation.md`〈上限〉).

use cm_model::InstanceId;

use super::super::limits::{Caps, Limit};
use super::{Board, Worker, is_active};

impl Board {
    /// Tasks `leader` handed out itself that run now; a team's tasks are the team's.
    fn active_led_by(&self, leader: InstanceId) -> usize {
        self.count(|job| is_led_by(job, leader) && is_active(job.state))
    }

    /// Everything `account` runs itself now: the sub-sessions open in it, the tasks it hands
    /// out itself (old ones) and every task it works on, in any team. Paused ones do not count.
    pub(in crate::team) fn load(&self, account: InstanceId, sub_sessions: usize) -> usize {
        self.count(|job| {
            (is_led_by(job, account) || job.helper == Some(account)) && is_active(job.state)
        })
        .saturating_add(sub_sessions)
    }

    /// Whether one more task of `leader` may run on `worker` (`docs/delegation.md`〈上限〉).
    pub(in crate::team) fn may_run(
        &self,
        leader: InstanceId,
        worker: Worker<'_>,
        room: &Room,
    ) -> Result<(), String> {
        match room.caps.active {
            Limit::Role(active) if self.active_led_by(leader) >= active => {
                return Err(format!(
                    "this account already has {active} tasks running; wait for one to finish or pause one"
                ));
            }
            Limit::Total(limit) => {
                let load = self.load(leader, room.leader_sub_sessions);
                if load >= limit {
                    return Err(format!(
                        "this account runs at most {} at once, as the user set it, counting its \
                         sub-sessions and the tasks it hands over or works on, and {load} are \
                         running; wait for one to finish or pause one",
                        tasks(limit)
                    ));
                }
            }
            Limit::Role(_) | Limit::Open => {}
        }
        match (worker, room.helper) {
            (Worker::Account(helper), Limit::Role(limit))
                if self.active_helped_by(helper) >= limit =>
            {
                Err(format!(
                    "that account already works on {}; wait for one to finish or ask another account",
                    tasks(limit)
                ))
            }
            (Worker::Account(helper), Limit::Total(limit)) => {
                let load = self.load(helper, room.helper_sub_sessions);
                if load >= limit {
                    Err(format!(
                        "that account runs at most {} at once, as the user set it, counting its \
                         own sub-sessions and tasks, and {load} are running; wait for one to \
                         finish or ask another account",
                        tasks(limit)
                    ))
                } else {
                    Ok(())
                }
            }
            (Worker::Agent(agent), Limit::Role(limit) | Limit::Total(limit))
                if self.active_for_agent(agent) >= limit =>
            {
                Err(format!(
                    "that agent already works on {}; wait for one to finish or ask someone else",
                    tasks(limit)
                ))
            }
            // A helper account on automatic takes what the main account's own limit allows.
            _ => Ok(()),
        }
    }
}

/// Whether `leader` handed `job` out itself: an old task, or one from before teams. A team's
/// task belongs to the team; its `leader` is only who dispatched it.
pub(in crate::team) fn is_led_by(job: &cm_proto::TeamJob, leader: InstanceId) -> bool {
    job.leader == leader && !super::super::roles::place::is_team_owned(job)
}

/// What the main account and the helper of a task may still take on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) struct Room {
    pub(in crate::team) caps: Caps,
    /// Sub-sessions open in the main account now.
    pub(in crate::team) leader_sub_sessions: usize,
    /// How many tasks the helper takes at once: an account's limit ([`Limit::Open`] on
    /// automatic), or an agent's concurrency (as [`Limit::Role`]).
    pub(in crate::team) helper: Limit,
    /// Sub-sessions open in the helper account now; none for an agent.
    pub(in crate::team) helper_sub_sessions: usize,
}

/// "1 task", "3 tasks".
fn tasks(count: usize) -> String {
    if count == 1 {
        "1 task".to_owned()
    } else {
        format!("{count} tasks")
    }
}

#[cfg(test)]
#[path = "room_tests.rs"]
mod tests;
