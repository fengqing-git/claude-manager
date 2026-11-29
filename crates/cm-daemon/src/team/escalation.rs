//! Escalation (逐級升級, `docs/team-dispatch.md`〈逐級升級〉): rejections of a task's member are
//! counted (監工's or the person's `send_back`, a cross review asking for changes, a check that
//! failed the same way `checkRounds` times, an integration task sent back). Two at level 1 hand
//! the task to another member of its role able to do it (level 2); two more there fail it
//! (level 3), and 監工 splits it differently or rewrites it. Level 4, asking the user, is 監工's.

use std::sync::Arc;

use cm_proto::{
    ESCALATE_AFTER_REJECTIONS, MAX_ESCALATION_LEVEL, TeamActivityWhat, TeamEscalated,
    TeamEscalation, TeamHandoverCause, TeamHistoryEntry, TeamJobState, TeamMemberName,
    TeamMemberRef, TeamNotificationKind, TeamWorker,
};
use jiff::Timestamp;

use super::Team;
use super::board::Entry;
use super::dispatch::kinds::eligibility_among;
use super::dispatch::profile::{ability, agent_kind};
use super::finish::worker_key;
use super::note::Note;
use super::outcomes::Credit;
use super::scheduler::plan::{WorkerKey, World};
use super::scheduler::roles::{Said, fits_worker, widened};

/// What 監工 hears when a task fails at level 3, worded by how many members worked on it: in a
/// role where nobody else can do it, level 2 keeps the one it had.
pub(in crate::team) fn failed_text(members: usize) -> String {
    let who = match members {
        0 | 1 => "Its only member could not get it accepted, and nobody else in its role can do \
                  it."
        .to_owned(),
        2 => "Two members could not get it accepted.".to_owned(),
        many => format!("{many} members could not get it accepted."),
    };
    format!("{who} Split it differently or rewrite it; if you cannot, ask the user.")
}

/// What one more rejection does to a task's escalation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum Next {
    /// Counted at its level.
    Count(TeamEscalation),
    /// Level 2: another member takes it, when the role has one.
    Escalate(TeamEscalation),
    /// Level 3: it fails.
    Fail(TeamEscalation),
}

/// What one more rejection makes of `current` (level 1 and none counted when there is none).
pub(in crate::team) fn next(current: Option<&TeamEscalation>, now: Timestamp) -> Next {
    let level = current.map_or(1, |escalation| escalation.level.max(1));
    let rejections = current
        .map_or(0, |escalation| escalation.rejections)
        .saturating_add(1);
    let from = current.and_then(|escalation| escalation.from.clone());
    if rejections < ESCALATE_AFTER_REJECTIONS || level >= MAX_ESCALATION_LEVEL {
        return Next::Count(TeamEscalation {
            level,
            rejections,
            from,
            at: now,
        });
    }
    if level < 2 {
        Next::Escalate(TeamEscalation {
            level: 2,
            rejections,
            from,
            at: now,
        })
    } else {
        Next::Fail(TeamEscalation {
            level: MAX_ESCALATION_LEVEL,
            rejections,
            from,
            at: now,
        })
    }
}

/// One rejection, planned: what it does, and the member that would take the task over.
#[derive(Debug, Clone)]
pub(in crate::team) struct Planned {
    pub(in crate::team) next: Next,
    /// With [`Next::Escalate`]: someone else of the role can do it.
    pub(in crate::team) has_someone: bool,
}

/// What a planned rejection came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Came {
    /// Nothing to count: no team, a review task, an old task.
    Nothing,
    Counted,
    /// Level 2, and another member takes it.
    HandedOver,
    /// Level 2 with nobody else: it stays with its member.
    Stayed,
    Failed,
}

impl Team {
    /// What one more rejection of task `id` would do; `None` for a task that is not counted.
    pub(in crate::team) async fn plan_rejection(&self, id: &str) -> Option<Planned> {
        let (team, current) = {
            let board = self.board();
            let entry = board.get(id)?;
            if !is_counted(entry) {
                return None;
            }
            let place = entry.job.place.as_ref()?;
            (place.team.clone(), place.flow.escalation.clone())
        };
        let next = next(current.as_ref(), Timestamp::now());
        let has_someone = match &next {
            Next::Escalate(_) => {
                let world = self.routing_reading(&team).await.world;
                let board = self.board();
                board
                    .get(id)
                    .is_some_and(|entry| another_member(entry, &world).is_some())
            }
            Next::Count(_) | Next::Fail(_) => false,
        };
        Some(Planned { next, has_someone })
    }

    /// Counts one rejection of task `id` now: [`Team::plan_rejection`], then
    /// [`Team::apply_rejection`].
    pub(in crate::team) async fn reject(self: &Arc<Self>, id: &str) -> Came {
        match self.plan_rejection(id).await {
            Some(planned) => self.apply_rejection(id, planned, true).await,
            None => Came::Nothing,
        }
    }

    /// Does what `planned` says to task `id`, which is not running: keeps the count, hands it
    /// to another member when `may_hand_over` (the scheduler picks whom:
    /// `scheduler::escalated`), or fails it and tells 監工 at once. Without `may_hand_over`
    /// (a third round of cross review asking for changes, which 監工 decides) a level 2 keeps
    /// its member.
    pub(in crate::team) async fn apply_rejection(
        self: &Arc<Self>,
        id: &str,
        planned: Planned,
        may_hand_over: bool,
    ) -> Came {
        let Some(member) = self.board().get(id).and_then(member_of) else {
            return Came::Nothing;
        };
        let now = Timestamp::now();
        let rejections = match &planned.next {
            Next::Count(counted) | Next::Escalate(counted) | Next::Fail(counted) => {
                counted.rejections
            }
        };
        let (escalation, came) = match planned.next {
            Next::Count(escalation) => (escalation, Came::Counted),
            Next::Escalate(_) => {
                let came = if planned.has_someone && may_hand_over {
                    Came::HandedOver
                } else {
                    Came::Stayed
                };
                (
                    TeamEscalation {
                        level: 2,
                        rejections: 0,
                        from: (came == Came::HandedOver).then(|| member.named.clone()),
                        at: now,
                    },
                    came,
                )
            }
            Next::Fail(escalation) => (escalation, Came::Failed),
        };
        let members = if came == Came::Failed {
            self.members_tried(id, &member.key).await
        } else {
            0
        };
        // Handed away or failed: a failure on the member's record, before the history says so.
        match came {
            Came::HandedOver => self.credit_outcome(id, Credit::EscalatedAway).await,
            Came::Failed => self.credit_outcome(id, Credit::FailedEscalated).await,
            Came::Nothing | Came::Counted | Came::Stayed => {}
        }
        let level = escalation.level;
        self.change(id, true, |entry| {
            if let Some(place) = entry.job.place.as_mut() {
                place.flow.escalation = Some(escalation);
            }
            match came {
                Came::HandedOver => {
                    entry.avoid = Some(member.key.clone());
                    entry.avoid_cause = Some(TeamHandoverCause::Escalated);
                }
                Came::Failed => {
                    entry.job.state = TeamJobState::Failed;
                    entry.job.waiting = None;
                    entry.job.step = None;
                    entry.pending = None;
                    entry.note = Some(Note::Escalated {
                        rejections,
                        members: u32::try_from(members).unwrap_or(u32::MAX),
                    });
                }
                Came::Nothing | Came::Counted | Came::Stayed => {}
            }
        })
        .await;
        self.keep_links(id).await;
        if came == Came::Counted {
            return came;
        }
        tracing::info!(
            job = id,
            level,
            rejections,
            "a task moved up an escalation level"
        );
        self.add_history(
            id,
            TeamHistoryEntry::Escalated(TeamEscalated {
                level,
                rejections,
                from: member.worker.clone(),
                at: now,
            }),
        )
        .await;
        self.add_job_activity(id, TeamActivityWhat::Escalated { level })
            .await;
        if came == Came::Failed {
            self.notify(id, TeamNotificationKind::Failed, &failed_text(members))
                .await;
            let team = self
                .board()
                .get(id)
                .and_then(|entry| entry.role().map(|(team, _)| team.to_owned()));
            if let Some(team) = team {
                self.settle_task(&team, id).await;
            }
            self.kick();
        }
        came
    }

    /// How many members worked on task `id`, `current` among them: those whose runs, handovers
    /// and escalations its history keeps.
    async fn members_tried(&self, id: &str, current: &WorkerKey) -> usize {
        let mut tried: Vec<WorkerKey> = vec![current.clone()];
        for entry in self.history_entries(id).await.unwrap_or_default() {
            let worker = match entry {
                TeamHistoryEntry::Attempt(attempt) => attempt.worker,
                TeamHistoryEntry::Reassigned(reassigned) => reassigned.from,
                TeamHistoryEntry::Escalated(escalated) => escalated.from,
                _ => continue,
            };
            let key = match (worker.helper, worker.agent) {
                (Some(account), _) => WorkerKey::Account(account),
                (None, Some(agent)) => WorkerKey::Agent(agent),
                (None, None) => continue,
            };
            if !tried.contains(&key) {
                tried.push(key);
            }
        }
        tried.len()
    }

    /// The person or 監工 moved the task to a member by hand: its rejections count from none,
    /// at the level it reached.
    pub(in crate::team) async fn reset_rejections(&self, id: &str) {
        let has_count = self
            .board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref()?.flow.escalation.as_ref())
            .is_some_and(|escalation| escalation.rejections > 0);
        if !has_count {
            return;
        }
        self.change(id, true, |entry| {
            if let Some(escalation) = entry
                .job
                .place
                .as_mut()
                .and_then(|place| place.flow.escalation.as_mut())
            {
                escalation.rejections = 0;
            }
        })
        .await;
        self.keep_links(id).await;
    }

    /// The task was accepted, or tried again after it failed at level 3: it starts over at
    /// level 1. Only the latter forgets the level when `only_failed`.
    pub(in crate::team) async fn clear_escalation(&self, id: &str, only_failed: bool) {
        let clears = self
            .board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref()?.flow.escalation.as_ref())
            .is_some_and(|escalation| !only_failed || escalation.level >= MAX_ESCALATION_LEVEL);
        if !clears {
            return;
        }
        self.change(id, true, |entry| {
            if let Some(place) = entry.job.place.as_mut() {
                place.flow.escalation = None;
            }
        })
        .await;
        self.keep_links(id).await;
    }
}

/// Whether rejections of this task count: a team's task, not old, not a review task.
fn is_counted(entry: &Entry) -> bool {
    entry.job.place.as_ref().is_some_and(|place| {
        place.role.is_some() && !place.is_legacy && place.flow.reviews.is_none()
    })
}

/// The member a task is with, as history and the feed name it.
struct Member {
    key: WorkerKey,
    worker: TeamWorker,
    named: TeamMemberName,
}

fn member_of(entry: &Entry) -> Option<Member> {
    let key = worker_key(entry).or_else(|| entry.avoid.clone())?;
    let name = entry.job.helper_name.clone();
    Some(Member {
        worker: TeamWorker {
            helper: match &key {
                WorkerKey::Account(account) => Some(*account),
                WorkerKey::Agent(_) => None,
            },
            agent: match &key {
                WorkerKey::Agent(agent) => Some(agent.clone()),
                WorkerKey::Account(_) => None,
            },
            name: name.clone(),
        },
        named: TeamMemberName {
            worker: TeamMemberRef::from(&key),
            name,
        },
        key,
    })
}

/// Another member of the task's role who could take it for good: it fits the task's
/// eligibility and engine, can do its kind (any member, for a task without one), and is still
/// there. A pinned task has no other.
pub(in crate::team) fn another_member(entry: &Entry, world: &World) -> Option<WorkerKey> {
    let said = Said::of(entry);
    if said.pinned.is_some() {
        return None;
    }
    let current = worker_key(entry)?;
    let (team, role) = entry.role()?;
    let role = world.teams.get(team)?.roles.get(role)?;
    let asked = entry.order.model.as_deref();
    // As the scheduler reads it: within the role, and widened when it named only this member.
    let own = eligibility_among(&entry.job.eligibility, |worker| {
        role.position(&WorkerKey::from(worker)).is_some()
    });
    let eligibility = widened(&own, &current);
    let needs = said.needs();
    role.members
        .iter()
        .filter(|member| member.key != current)
        .filter(|member| fits_worker(&eligibility, &member.key, agent_kind(world, &member.key)))
        .filter(|member| needs.are_met_by(world, &member.key))
        .filter(|member| match &member.key {
            WorkerKey::Account(account) => world.accounts.contains_key(account),
            WorkerKey::Agent(agent) => world.agents.contains_key(agent),
        })
        .find(|member| {
            said.kind.is_none_or(|kind| {
                ability(
                    world,
                    &member.key,
                    member.model.as_deref(),
                    role.model.as_deref(),
                    asked,
                )
                .is_some_and(|ability| ability.can_do(kind))
            })
        })
        .map(|member| member.key.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(level: u8, rejections: u32) -> TeamEscalation {
        TeamEscalation {
            level,
            rejections,
            from: None,
            at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn the_lead_hears_how_many_members_tried() {
        assert!(failed_text(1).starts_with("Its only member could not get it accepted"));
        assert!(failed_text(2).starts_with("Two members could not get it accepted."));
        assert!(failed_text(3).starts_with("3 members could not get it accepted."));
        assert!(failed_text(1).ends_with("if you cannot, ask the user."));
    }

    #[test]
    fn two_rejections_a_level_then_it_fails() {
        let now = Timestamp::UNIX_EPOCH;
        assert_eq!(next(None, now), Next::Count(at(1, 1)));
        assert_eq!(next(Some(&at(1, 1)), now), Next::Escalate(at(2, 2)));
        assert_eq!(next(Some(&at(2, 0)), now), Next::Count(at(2, 1)));
        assert_eq!(next(Some(&at(2, 1)), now), Next::Fail(at(3, 2)));
        assert_eq!(
            next(Some(&at(3, 0)), now),
            Next::Count(at(3, 1)),
            "a failed task tried again without starting over keeps counting"
        );
    }
}
