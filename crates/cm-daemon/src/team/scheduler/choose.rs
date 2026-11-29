//! Scoring the members of a role that could take a task with a kind, and the reason the one
//! chosen is given (`docs/team-dispatch.md`〈挑人〉、〈安排與理由〉).

use cm_proto::{TeamDispatchPolicy, TeamPlacementFactor};

use super::super::board::Entry;
use super::super::dispatch::profile::ability;
use super::super::dispatch::quota::{self, Headroom};
use super::super::dispatch::score::{self, Context, Facts, Scored};
use super::super::limits::Limit;
use super::plan::{WorkerKey, World};
use super::roles::{Candidate, MemberSlot, RoleView, Said};
use super::tally::Tally;

/// What a task shares with earlier work, for continuity.
#[derive(Debug, Clone, Default)]
pub(in crate::team) struct Ties {
    pub(in crate::team) job: String,
    pub(in crate::team) depends_on: Vec<String>,
    pub(in crate::team) goal: Option<String>,
    pub(in crate::team) areas: Vec<String>,
}

impl Ties {
    pub(in crate::team) fn of(entry: &Entry) -> Self {
        let place = entry.job.place.as_ref();
        // An integration task builds on the task whose merge it resolves, as on a dependency
        // (`docs/team-dispatch.md`〈整合任務〉: its member first, not pinned).
        let continues = place
            .and_then(|place| place.flow.integrates.as_ref())
            .map(|integrates| integrates.job.clone());
        Self {
            job: entry.job.id.clone(),
            depends_on: entry
                .job
                .depends_on
                .iter()
                .cloned()
                .chain(continues)
                .collect(),
            goal: place.and_then(|place| place.goal.clone()),
            areas: place
                .and_then(|place| place.work.as_ref())
                .map(|work| work.areas.clone())
                .unwrap_or_default(),
        }
    }
}

/// A worker's usage left as scoring counts it.
pub(in crate::team) fn headroom(world: &World, worker: &WorkerKey) -> Headroom {
    match worker {
        WorkerKey::Account(account) => quota::of_account(world.quota.get(account), world.now),
        WorkerKey::Agent(agent) => world
            .headroom
            .get(agent)
            .cloned()
            .unwrap_or_else(Headroom::unknown),
    }
}

/// Everything scoring the members of one role for one task reads.
pub(in crate::team) struct Scoring<'a> {
    pub(in crate::team) world: &'a World,
    pub(in crate::team) tally: &'a Tally,
    pub(in crate::team) team: &'a str,
    pub(in crate::team) role_id: &'a str,
    pub(in crate::team) role: &'a RoleView,
    pub(in crate::team) policy: &'a TeamDispatchPolicy,
    pub(in crate::team) said: &'a Said,
    pub(in crate::team) asked: Option<&'a str>,
    pub(in crate::team) ties: &'a Ties,
}

impl Scoring<'_> {
    /// What scoring `member` at `position` knows.
    pub(in crate::team) fn facts(&self, member: &MemberSlot, position: usize) -> Facts {
        let ability = ability(
            self.world,
            &member.key,
            member.model.as_deref(),
            self.role.model.as_deref(),
            self.asked,
        );
        let kind = self.said.kind;
        let headroom = headroom(self.world, &member.key);
        let (runs_on, platforms) = self.world.profiles.platforms(&member.key);
        Facts {
            kind,
            is_capable: kind
                .is_some_and(|kind| ability.as_ref().is_some_and(|ability| ability.can_do(kind))),
            learned: kind.and_then(|kind| ability.as_ref()?.learned(kind)),
            tier: ability.map_or(cm_proto::CostTier::Medium, |ability| ability.profile.cost),
            preference: self.policy.cost,
            size: self.said.size,
            headroom: headroom.permille,
            is_estimate: headroom.is_estimate(),
            load: self.load(member),
            continuity: self.continuity(&member.key),
            position,
            count: self.role.members.len(),
            platform: super::super::dispatch::platform::part(
                self.said.platform,
                runs_on,
                &platforms,
            ),
        }
    }

    pub(in crate::team) fn score(&self, candidate: &Candidate) -> Scored {
        score::score(self.facts(&candidate.member, candidate.position))
    }

    /// The fullest of the member's assignment, its account's own limit and its agent's
    /// concurrency, per mille.
    fn load(&self, member: &MemberSlot) -> u32 {
        let here = (
            self.tally.assignment(self.team, self.role_id, &member.key),
            member.concurrency,
        );
        let own = match &member.key {
            WorkerKey::Account(account) => {
                self.world
                    .accounts
                    .get(account)
                    .and_then(|found| match found.limit {
                        Limit::Total(limit) => Some((
                            self.tally.load(*account).saturating_add(found.sub_sessions),
                            limit,
                        )),
                        Limit::Role(_) | Limit::Open => None,
                    })
            }
            WorkerKey::Agent(agent) => self
                .world
                .agents
                .get(agent)
                .map(|slot| (self.tally.agent_running(agent), slot.concurrency)),
        };
        let parts: Vec<(usize, usize)> = std::iter::once(here).chain(own).collect();
        score::load(&parts)
    }

    /// The task of the team it did last that this one builds on most, within 7 days.
    fn continuity(&self, worker: &WorkerKey) -> Option<(u32, String)> {
        let since = self
            .world
            .now
            .checked_sub(quota::WEEK)
            .unwrap_or(jiff::Timestamp::MIN);
        let ties = self.ties;
        self.tally
            .done_by(self.team, worker)
            .iter()
            .filter(|done| done.at >= since && done.job != ties.job)
            .filter_map(|done| {
                let same_goal = ties.goal.is_some() && done.goal == ties.goal;
                let part = if ties.depends_on.contains(&done.job) {
                    score::DEPENDED_ON
                } else if same_goal && score::areas_overlap(&ties.areas, &done.areas) {
                    score::SAME_AREAS
                } else if same_goal {
                    score::SAME_GOAL
                } else {
                    return None;
                };
                Some((part, done.job.clone()))
            })
            .max_by(|first, second| first.0.cmp(&second.0).then(second.1.cmp(&first.1)))
    }

    /// Why `candidates[chosen]` takes the task.
    pub(in crate::team) fn factors(
        &self,
        candidates: &[Candidate],
        chosen: usize,
    ) -> Vec<TeamPlacementFactor> {
        let Some(picked) = candidates.get(chosen) else {
            return Vec::new();
        };
        let scored = picked
            .scored
            .clone()
            .unwrap_or_else(|| score::score(self.facts(&picked.member, picked.position)));
        let others = || {
            candidates
                .iter()
                .enumerate()
                .filter(move |(index, _)| *index != chosen)
                .map(|(_, other)| other)
        };
        let running = |candidate: &Candidate| {
            self.tally
                .assignment(self.team, self.role_id, &candidate.member.key)
        };
        let ties: Vec<&Candidate> = others()
            .filter(|other| {
                other
                    .scored
                    .as_ref()
                    .is_some_and(|other| other.total == scored.total)
            })
            .collect();
        let context = Context {
            is_only: candidates.len() == 1,
            engine: self.said.engine,
            is_owner_order: picked.scored.is_some()
                && !ties.is_empty()
                && ties.iter().all(|other| other.position > picked.position),
            is_light: running(picked) == 0 && others().any(|other| running(other) > 0),
        };
        score::factors(&scored, context)
    }
}
