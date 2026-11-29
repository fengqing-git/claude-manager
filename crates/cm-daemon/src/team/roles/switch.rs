//! When a task of a team changes members (`docs/role-teams.md`〈排程與換人〉), beside what
//! the scheduler decides for a waiting task (`scheduler/roles.rs`):
//!
//! - a running task whose member was paused, taken out of the role, signed out or cannot run
//!   pauses as its step ends and goes to the next member ([`Team::hand_over_running`]);
//! - at the end of a run (`finish.rs`, [`switch_after_run`]): runs that failed for the
//!   network or Linux `failures_before_switch` times in a row on one member move the task on
//!   (it fails once every member of the role has failed), a run that ended for the member's
//!   sign-in moves it at once, and an agent's usage limit moves it unless the agent said it
//!   resets within 5 hours (then it waits, unless the role switches on 5-hour limits too).

use cm_proto::{TeamActivityWhat, TeamHandoverCause, TeamJobState, TeamWorkerState};
use jiff::{SignedDuration, Timestamp};

use super::super::Team;
use super::super::board::Wish;
use super::super::finish::worker_key;
use super::super::note::Note;
use super::super::recovery::Recovery;
use super::super::scheduler::plan::{WorkerKey, World};
use super::super::scheduler::roles::{
    MemberSlot, NotFree, RoleView, TeamView, WorkerRoom, leaving,
};

/// An agent's limit that resets within this long is waited for, like an account's 5-hour one.
pub(in crate::team) const AGENT_WAIT: SignedDuration = SignedDuration::from_hours(5);

impl Team {
    /// Asks every running task whose member leaves it (paused by the person, out of the role,
    /// signed out, or an agent that cannot run) to pause as its step ends; it then goes to the
    /// next member (`finish.rs`). The person hears of members that need them in the feed.
    pub(in crate::team) async fn hand_over_running(&self, world: &World) {
        let mut asked = Vec::new();
        {
            let mut board = self.board();
            let ids: Vec<String> = board
                .entries()
                .filter(|entry| {
                    entry.job.state == TeamJobState::Working
                        && entry.wish.is_some()
                        && entry.handing_over.is_none()
                        && entry.yielding_to.is_none()
                        && entry.role().is_some()
                })
                .map(|entry| entry.job.id.clone())
                .collect();
            for id in ids {
                let Some(entry) = board.get(&id) else {
                    continue;
                };
                let Some(role) = entry.role().and_then(|(team, role)| {
                    world.teams.get(team).and_then(|team| team.roles.get(role))
                }) else {
                    continue;
                };
                let Some(leaving) = leaving(entry, role, world, false) else {
                    continue;
                };
                let cause = leaving.cause.filter(|cause| {
                    matches!(
                        cause,
                        TeamHandoverCause::MemberHeld
                            | TeamHandoverCause::MemberRemoved
                            | TeamHandoverCause::SignInEnded
                            | TeamHandoverCause::Unavailable
                    )
                });
                let Some(cause) = cause.filter(|_| worker_key(entry) == Some(leaving.worker))
                else {
                    continue;
                };
                let Some(entry) = board.get_mut(&id) else {
                    continue;
                };
                if let Some(wish) = &entry.wish {
                    wish.send_replace(Wish::Pause);
                }
                entry.handing_over = Some(cause);
                entry.job.state = TeamJobState::Pausing;
                entry.job.updated_at = Timestamp::now();
                asked.push((id, self.view(entry), cause));
            }
        }
        for (id, job, cause) in asked {
            tracing::info!(job = id, ?cause, "a task pauses to go to another member");
            self.publish(job);
            let state = match cause {
                TeamHandoverCause::SignInEnded => Some(TeamWorkerState::SignedOut),
                TeamHandoverCause::Unavailable => Some(TeamWorkerState::Unavailable),
                _ => None,
            };
            if let Some(state) = state {
                self.add_job_activity(&id, TeamActivityWhat::MemberNeedsYou { state })
                    .await;
            }
        }
    }

    /// The member a task of a role would go to next (下一位備援): the first after its member in
    /// the role's order, going round, that is not paused and has not failed on it.
    pub(in crate::team) async fn next_member(&self, job: &str) -> Option<cm_proto::TeamMemberName> {
        let (team, role, current, failed) = {
            let board = self.board();
            let entry = board.get(job)?;
            let (team, role) = entry.role()?;
            (
                team.to_owned(),
                role.to_owned(),
                worker_key(entry),
                entry.failed_members.clone(),
            )
        };
        let role = self.role_view(&team, &role).await?;
        let held = self.held_workers().await;
        let count = role.members.len();
        let after = current.as_ref().and_then(|current| {
            role.members
                .iter()
                .position(|member| member.key == *current)
        });
        (0..count)
            .map(|step| match after {
                Some(after) => (after + 1 + step) % count,
                None => step,
            })
            .map(|index| &role.members[index])
            .find(|member| {
                Some(&member.key) != current.as_ref()
                    && !failed.contains(&member.key)
                    && !member.key.is_in(&held)
            })
            .map(|member| cm_proto::TeamMemberName {
                worker: (&member.key).into(),
                name: member.name.clone(),
            })
    }

    /// Whether `member` of `role` could take one more task now, for a person handing a task
    /// to it by name (`team.reassign {to}`): not paused, signed in, past no usage limit, and
    /// with room in this assignment and under its own limit. The refusal says why, in words
    /// and as a reason the app words itself.
    pub(in crate::team) async fn may_take_now(
        &self,
        team: &str,
        role: &str,
        member: &cm_proto::TeamMember,
    ) -> Result<(), NotFree> {
        let (slot, room) = self.member_room(member).await?;
        self.board().may_run_role(team, role, &slot, &room)
    }

    /// The same apart from room: what the room check then needs, which the caller makes while
    /// it holds the board to start the task, so two starts never both take the last place.
    pub(in crate::team) async fn member_room(
        &self,
        member: &cm_proto::TeamMember,
    ) -> Result<(MemberSlot, WorkerRoom), NotFree> {
        let name = &member.name;
        if self.held_workers().await.contains(&member.worker) {
            return Err(NotFree::new(
                "member_held",
                format!("{name} is paused; let it work again first"),
            ));
        }
        let key = WorkerKey::from(&member.worker);
        let room = match &key {
            WorkerKey::Account(account) => {
                if self.linux.is_sign_in_ended(*account) {
                    return Err(NotFree::new(
                        "member_signed_out",
                        format!(
                            "{name}'s Claude Code sign-in ended; sign in again in its terminal \
                             first"
                        ),
                    ));
                }
                let standing = self
                    .quota
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .standing(*account, Timestamp::now());
                if let Some((_, until)) = standing.limited {
                    return Err(NotFree::new(
                        "member_limited",
                        format!("{name} reached a usage limit until {until}; pick another member"),
                    ));
                }
                let account = *account;
                let limit = self
                    .store
                    .call(move |store| store.instance(account))
                    .await
                    .ok()
                    .flatten()
                    .and_then(|instance| instance.task_limit);
                WorkerRoom::Account(
                    super::super::limits::per_helper(limit),
                    self.sub_sessions.count(account),
                )
            }
            WorkerKey::Agent(agent) => {
                let agent = agent.clone();
                let concurrency = self
                    .store
                    .call(move |store| store.host_agent(&agent))
                    .await
                    .ok()
                    .flatten()
                    .map_or(1, |agent| {
                        usize::try_from(agent.concurrency).unwrap_or(usize::MAX)
                    });
                WorkerRoom::Agent(concurrency.max(1))
            }
        };
        let slot = MemberSlot {
            key,
            name: name.clone(),
            concurrency: usize::try_from(member.concurrency.max(1)).unwrap_or(usize::MAX),
            model: member.model.clone(),
        };
        Ok((slot, room))
    }

    /// Whether task `id` of `role` in `team` may go on with its member now (`resume`,
    /// `reply`), room aside: what the room check needs (`member_room`), or why it cannot, and
    /// the task then waits for its member or the next one. Refused outright for a task whose
    /// worktree is gone or being removed.
    pub(in crate::team) async fn member_may_go_on(
        &self,
        id: &str,
        team: &str,
        role: &str,
    ) -> Result<Result<(MemberSlot, WorkerRoom), NotFree>, super::super::jobs::Refusal> {
        use super::super::jobs::{Refusal, refused};
        let worker = {
            let board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            if entry.job.cleaned {
                return Err(refused(
                    "the task's worktree was removed, so it cannot continue",
                ));
            }
            if entry.is_cleaning {
                return Err(refused(super::super::clean::CLEANING));
            }
            worker_key(entry)
        };
        let Some(found) = self.role_team(team).await else {
            return Err(refused("the task's team was deleted"));
        };
        let member = found
            .roles
            .iter()
            .find(|found| found.id == role)
            .and_then(|found| {
                found
                    .members
                    .iter()
                    .find(|member| worker.as_ref() == Some(&WorkerKey::from(&member.worker)))
            });
        Ok(match member {
            Some(member) => self.member_room(member).await,
            None => Err(NotFree::new(
                "not_in_role",
                "its member is no longer in the task's role".into(),
            )),
        })
    }

    /// What made `worker` fail on tasks is fixed (signed in again, or a person ended its
    /// rest): the tasks it failed on may go to it again, as to anyone in their roles.
    pub(in crate::team) async fn forgive_member(&self, worker: &WorkerKey) {
        let forgiven: Vec<String> = {
            let mut board = self.board();
            let ids = board.ids(|_| true);
            ids.into_iter()
                .filter(|id| {
                    board
                        .get_mut(id)
                        .is_some_and(|entry| entry.failed_members.remove(worker))
                })
                .collect()
        };
        if forgiven.is_empty() {
            return;
        }
        for id in &forgiven {
            self.save(id).await;
        }
        tracing::info!(
            ?worker,
            tasks = forgiven.len(),
            "a member may take the tasks it failed on again"
        );
        self.kick();
    }

    /// The task's role as the scheduler sees it now, for the end of its run.
    pub(in crate::team) async fn role_view(&self, team: &str, role: &str) -> Option<RoleView> {
        let team = self.role_team(team).await?;
        TeamView::of(&team).roles.remove(role)
    }
}

/// What the end of a run of a team's task knows.
pub(in crate::team) struct RunFacts<'a> {
    pub(in crate::team) state: TeamJobState,
    pub(in crate::team) note: Option<&'a Note>,
    pub(in crate::team) recovery: &'a Recovery,
    pub(in crate::team) worker: &'a WorkerKey,
    pub(in crate::team) role: &'a RoleView,
    /// Members whose runs kept failing on it before this one.
    pub(in crate::team) failed: &'a std::collections::BTreeSet<WorkerKey>,
    /// For an agent's usage limit: when it said it resets (`None` when it did not say).
    pub(in crate::team) agent_reset: Option<Timestamp>,
    pub(in crate::team) now: Timestamp,
}

/// Whether the task goes to the next member of its role after this run, and why.
pub(in crate::team) fn switch_after_run(facts: &RunFacts<'_>) -> Option<TeamHandoverCause> {
    match facts.recovery {
        // Its tries on this member are used up: the next member, while one has not failed.
        Recovery::GiveUp(_) if facts.role.failures_switch => {
            let others =
                facts.role.members.iter().any(|member| {
                    member.key != *facts.worker && !facts.failed.contains(&member.key)
                });
            others.then_some(TeamHandoverCause::Failures)
        }
        Recovery::Limited { .. } if matches!(facts.worker, WorkerKey::Agent(_)) => {
            let is_near = facts
                .agent_reset
                .is_some_and(|until| until <= facts.now + AGENT_WAIT);
            if !is_near {
                Some(TeamHandoverCause::WeeklyLimit)
            } else if facts.role.five_hour_switches {
                Some(TeamHandoverCause::FiveHourLimit)
            } else {
                None
            }
        }
        _ if facts.state == TeamJobState::Failed
            && matches!(facts.worker, WorkerKey::Account(_))
            && matches!(facts.note, Some(Note::SignedOut { .. })) =>
        {
            Some(TeamHandoverCause::SignInEnded)
        }
        _ => None,
    }
}

/// The automatic tries a task's runs took in a row on its current member: as
/// `recovery::automatic_tries`, counted from the last handover too.
pub(in crate::team) fn member_tries(entries: &[cm_proto::TeamHistoryEntry]) -> (u32, u32) {
    let since = entries
        .iter()
        .rposition(|entry| matches!(entry, cm_proto::TeamHistoryEntry::Reassigned(_)))
        .map_or(0, |index| index + 1);
    super::super::recovery::automatic_tries(&entries[since..])
}

/// How many automatic tries a task of `role` gets on one member before it moves on.
pub(in crate::team) fn tries_on_member(role: &RoleView) -> u32 {
    if role.failures_switch {
        u32::from(role.failures_before_switch).saturating_sub(1)
    } else {
        super::super::recovery::MAX_RETRIES
    }
}

#[cfg(test)]
#[path = "members_tests.rs"]
mod members_tests;
#[cfg(test)]
#[path = "switch_tests.rs"]
mod tests;
