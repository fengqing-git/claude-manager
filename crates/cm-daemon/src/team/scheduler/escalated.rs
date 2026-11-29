//! Who takes a task over after it was sent back too often (`docs/team-dispatch.md`〈逐級升級〉,
//! level 2): another member of its role able to do it, one of a higher cost tier first, then
//! one running another engine, then by its score as any task would be.

use cm_proto::CostTier;

use super::super::dispatch::profile::engine;
use super::choose::Scoring;
use super::plan::WorkerKey;
use super::roles::{Candidate, MemberSlot};

/// Puts the candidates of an escalated handover in the order they are tried; the member it
/// leaves comes last.
pub(super) fn order(candidates: &mut [Candidate], scoring: &Scoring<'_>, left: &WorkerKey) {
    let from = (tier(scoring, left), engine(scoring.world, left));
    let has_capable = candidates.iter().any(Candidate::is_capable);
    candidates.sort_by_key(|candidate| {
        let key = rank(
            from,
            (
                scoring.facts(&candidate.member, candidate.position).tier,
                engine(scoring.world, &candidate.member.key),
            ),
        );
        (
            candidate.is_left,
            has_capable && !candidate.is_capable(),
            key,
            std::cmp::Reverse(candidate.scored.as_ref().map_or(0, |scored| scored.total)),
            candidate.position,
        )
    });
}

/// A member's place among the others: a higher cost tier than `from` first, then another
/// engine.
pub(in crate::team) fn rank(
    from: (CostTier, Option<cm_proto::WorkerEngine>),
    member: (CostTier, Option<cm_proto::WorkerEngine>),
) -> (bool, bool) {
    (member.0 <= from.0, from.1.is_some() && member.1 == from.1)
}

/// The cost tier `worker` runs at in the role being scored, as a member or not.
fn tier(scoring: &Scoring<'_>, worker: &WorkerKey) -> CostTier {
    let (member, position) = match scoring.role.position(worker) {
        Some(position) => (scoring.role.members[position].clone(), position),
        None => (
            MemberSlot {
                key: worker.clone(),
                name: String::new(),
                concurrency: 1,
                model: None,
            },
            0,
        ),
    };
    scoring.facts(&member, position).tier
}

#[cfg(test)]
mod tests {
    use cm_proto::WorkerEngine;

    use super::*;

    #[test]
    fn a_higher_tier_comes_first_then_another_engine() {
        let from = (CostTier::Medium, Some(WorkerEngine::Claude));
        let mut members = [
            ("same", (CostTier::Medium, Some(WorkerEngine::Claude))),
            ("cheaper codex", (CostTier::Low, Some(WorkerEngine::Codex))),
            (
                "dearer claude",
                (CostTier::High, Some(WorkerEngine::Claude)),
            ),
            ("dearer codex", (CostTier::High, Some(WorkerEngine::Codex))),
            (
                "same tier gemini",
                (CostTier::Medium, Some(WorkerEngine::Gemini)),
            ),
        ];
        members.sort_by_key(|(_, member)| rank(from, *member));
        let names: Vec<&str> = members.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "dearer codex",
                "dearer claude",
                "cheaper codex",
                "same tier gemini",
                "same"
            ]
        );
    }
}
