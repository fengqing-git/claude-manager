//! Who reviews a task (`docs/team-dispatch.md`〈挑審查者〉): a member that is not its author,
//! is in one of the team's roles but 監工, and is still there (whether it is free now does not
//! matter: the review task waits for it). In order:
//! 1. a member of another engine in a role covering `review` (by the role tie rule), by score;
//! 2. a member of another engine anywhere in the team able to do `review`, by score;
//! 3. a member of the same engine, first in those roles, then anywhere able to do `review`;
//! 4. nobody: the review is skipped.

use cm_proto::{
    LEAD_ROLE, TaskSize, Team as RoleTeam, TeamMemberName, TeamMemberRef, WorkKind, WorkerEngine,
};

use super::super::dispatch::kinds::covering;
use super::super::dispatch::profile::{ability, engine};
use super::super::dispatch::score;
use super::super::scheduler::choose::{Scoring, Ties};
use super::super::scheduler::plan::{WorkerKey, World};
use super::super::scheduler::roles::{MemberSlot, Said, Tally};

/// The member chosen to review, the role it reviews in, and whether it runs the author's
/// engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Reviewer {
    pub(in crate::team) member: TeamMemberName,
    pub(in crate::team) role: String,
    pub(in crate::team) same_engine: bool,
}

/// What picking reads.
pub(in crate::team) struct Pick<'a> {
    pub(in crate::team) team: &'a RoleTeam,
    pub(in crate::team) world: &'a World,
    pub(in crate::team) tally: &'a Tally,
    /// The member whose work is reviewed.
    pub(in crate::team) author: &'a WorkerKey,
    /// How big the review is.
    pub(in crate::team) size: TaskSize,
}

/// One member of a role that could review.
struct Seat<'a> {
    role: &'a str,
    slot: &'a MemberSlot,
    position: usize,
}

impl Pick<'_> {
    /// The reviewer for this round: `previous` (the last round's) while it may still review,
    /// else the first by the order above.
    pub(in crate::team) fn reviewer(&self, previous: Option<&TeamMemberRef>) -> Option<Reviewer> {
        if let Some(previous) = previous {
            let key = WorkerKey::from(previous);
            if let Some(seat) = self.seats().into_iter().find(|seat| seat.slot.key == key) {
                return Some(self.chosen(&seat));
            }
        }
        let author = engine(self.world, self.author);
        let other = |seat: &Seat<'_>| engine(self.world, &seat.slot.key) != author;
        let reviewing: Vec<String> =
            covering(self.team, WorkKind::Review, |role| !role.members.is_empty())
                .into_iter()
                .map(|role| role.id.clone())
                .collect();
        let in_reviewing = |seat: &Seat<'_>| reviewing.iter().any(|role| role == seat.role);
        let seats = self.seats();
        // 1. Review roles, another engine: role by role, the best in each.
        for role in &reviewing {
            let found = self.best(seats.iter().filter(|seat| seat.role == role && other(seat)));
            if let Some(seat) = found {
                return Some(self.chosen(seat));
            }
        }
        // 2. Anyone of another engine able to review.
        let found = self.best(
            seats
                .iter()
                .filter(|seat| other(seat) && self.can_review(seat)),
        );
        if let Some(seat) = found {
            return Some(self.chosen(seat));
        }
        // 3. The same engine: review roles first, then anyone able to review.
        for role in &reviewing {
            let found = self.best(
                seats
                    .iter()
                    .filter(|seat| seat.role == role && in_reviewing(seat)),
            );
            if let Some(seat) = found {
                return Some(self.chosen(seat));
            }
        }
        self.best(seats.iter().filter(|seat| self.can_review(seat)))
            .map(|seat| self.chosen(seat))
    }

    /// Every member that may review, role by role in the team's order: not the author, not
    /// 監工, still there.
    fn seats(&self) -> Vec<Seat<'_>> {
        let Some(view) = self.world.teams.get(&self.team.id) else {
            return Vec::new();
        };
        self.team
            .roles
            .iter()
            .filter(|role| role.id != LEAD_ROLE)
            .filter_map(|role| Some((role.id.as_str(), view.roles.get(&role.id)?)))
            .flat_map(|(role, found)| {
                found
                    .members
                    .iter()
                    .enumerate()
                    .map(move |(position, slot)| Seat {
                        role,
                        slot,
                        position,
                    })
            })
            .filter(|seat| seat.slot.key != *self.author && self.is_there(&seat.slot.key))
            .collect()
    }

    fn is_there(&self, worker: &WorkerKey) -> bool {
        match worker {
            WorkerKey::Account(account) => self.world.accounts.contains_key(account),
            WorkerKey::Agent(agent) => self.world.agents.contains_key(agent),
        }
    }

    fn can_review(&self, seat: &Seat<'_>) -> bool {
        let role_model = self
            .world
            .teams
            .get(&self.team.id)
            .and_then(|view| view.roles.get(seat.role))
            .and_then(|role| role.model.as_deref());
        ability(
            self.world,
            &seat.slot.key,
            seat.slot.model.as_deref(),
            role_model,
            None,
        )
        .is_some_and(|ability| ability.can_do(WorkKind::Review))
    }

    /// The best of `seats` by the phase 1 score for a review of this size; the first in the
    /// role's order between equals.
    fn best<'s>(&self, seats: impl Iterator<Item = &'s Seat<'s>>) -> Option<&'s Seat<'s>> {
        seats
            .map(|seat| (self.score(seat), seat))
            .max_by(|(first, one), (second, other)| {
                first
                    .cmp(second)
                    .then_with(|| other.position.cmp(&one.position))
            })
            .map(|(_, seat)| seat)
    }

    fn score(&self, seat: &Seat<'_>) -> u32 {
        let Some(role) = self
            .world
            .teams
            .get(&self.team.id)
            .and_then(|view| view.roles.get(seat.role))
        else {
            return 0;
        };
        let said = Said {
            kind: Some(WorkKind::Review),
            size: self.size,
            ..Said::default()
        };
        let ties = Ties::default();
        let scoring = Scoring {
            world: self.world,
            tally: self.tally,
            team: &self.team.id,
            role_id: seat.role,
            role,
            policy: &self.team.dispatch,
            said: &said,
            asked: None,
            ties: &ties,
        };
        score::score(scoring.facts(seat.slot, seat.position)).total
    }

    fn chosen(&self, seat: &Seat<'_>) -> Reviewer {
        Reviewer {
            member: TeamMemberName {
                worker: TeamMemberRef::from(&seat.slot.key),
                name: seat.slot.name.clone(),
            },
            role: seat.role.to_owned(),
            same_engine: engine(self.world, &seat.slot.key) == engine(self.world, self.author),
        }
    }
}

/// The engine a member runs, for what 監工 reads.
pub(in crate::team) fn engine_of(world: &World, worker: &TeamMemberRef) -> Option<WorkerEngine> {
    engine(world, &WorkerKey::from(worker))
}

// The team fixture's paths are a Mac's.
#[cfg(all(test, unix))]
mod tests {
    use cm_proto::TeamMemberRef;

    use super::*;
    use crate::team::board::Board;
    use crate::team::dispatch::route_tests::{Lab, codex, gemini, lab};

    fn pick(lab: &Lab, author: &WorkerKey, previous: Option<&TeamMemberRef>) -> Option<Reviewer> {
        let tally = Tally::of(&Board::default());
        Pick {
            team: &lab.team,
            world: &lab.world,
            tally: &tally,
            author,
            size: TaskSize::Small,
        }
        .reviewer(previous)
    }

    fn name(reviewer: &Option<Reviewer>) -> Option<(&str, &str, bool)> {
        reviewer.as_ref().map(|found| {
            (
                found.member.name.as_str(),
                found.role.as_str(),
                found.same_engine,
            )
        })
    }

    #[test]
    fn another_engine_in_the_review_role_first() {
        let mut lab = lab();
        let opus = WorkerKey::Account(lab.opus);
        let sonnet = WorkerKey::Account(lab.sonnet);
        lab.add("coding", &opus, None);
        lab.add("code_review", &sonnet, None);
        lab.add("code_review", &codex(), None);
        assert_eq!(
            name(&pick(&lab, &opus, None)),
            Some(("Codex", "code_review", false)),
            "Sonnet runs Opus's engine"
        );
    }

    #[test]
    fn then_anyone_of_another_engine_able_to_review_then_the_same_engine() {
        let mut lab = lab();
        let opus = WorkerKey::Account(lab.opus);
        let sonnet = WorkerKey::Account(lab.sonnet);
        lab.add("coding", &opus, None);
        lab.add("code_review", &sonnet, None);
        lab.add("testing", &gemini(), None);
        lab.set_profile(&gemini(), &[WorkKind::Review], None);
        assert_eq!(
            name(&pick(&lab, &opus, None)),
            Some(("Gemini", "testing", false)),
            "borrowed from another role, whatever the team says of borrowing"
        );
        lab.set_profile(&gemini(), &[WorkKind::Testing], None);
        assert_eq!(
            name(&pick(&lab, &opus, None)),
            Some(("Sonnet", "code_review", true)),
            "the same engine in the review role"
        );
        lab.role_mut("code_review").members.clear();
        lab.add("docs", &sonnet, None);
        lab.set_profile(&sonnet, &[WorkKind::Review], None);
        lab.refresh();
        assert_eq!(
            name(&pick(&lab, &opus, None)),
            Some(("Sonnet", "docs", true)),
            "the same engine anywhere, able to review"
        );
        lab.set_profile(&sonnet, &[WorkKind::Docs], None);
        assert_eq!(name(&pick(&lab, &opus, None)), None, "nobody: skipped");
    }

    #[test]
    fn the_author_never_reviews_itself_and_the_last_reviewer_stays() {
        let mut lab = lab();
        let opus = WorkerKey::Account(lab.opus);
        lab.add("code_review", &opus, None);
        assert_eq!(name(&pick(&lab, &opus, None)), None);
        lab.add("code_review", &codex(), None);
        lab.add("code_review", &gemini(), None);
        let first = pick(&lab, &opus, None).unwrap();
        let other = if first.member.name == "Codex" {
            TeamMemberRef::Agent(super::super::super::dispatch::route_tests::GEMINI.into())
        } else {
            TeamMemberRef::Agent(super::super::super::dispatch::route_tests::CODEX.into())
        };
        assert_eq!(
            pick(&lab, &opus, Some(&other)).unwrap().member.worker,
            other,
            "the last round's reviewer while it may still review"
        );
        lab.role_mut("code_review")
            .members
            .retain(|member| member.worker != other);
        lab.refresh();
        assert_ne!(
            pick(&lab, &opus, Some(&other)).unwrap().member.worker,
            other
        );
    }
}
