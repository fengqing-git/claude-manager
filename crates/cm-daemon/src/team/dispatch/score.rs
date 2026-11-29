//! Scoring the members that could take a task with a kind (`docs/team-dispatch.md`〈挑人〉):
//! whole numbers only. Each part is 0–1000 and the total is the sum of weight × part (the
//! weights add up to 100, so at most 100,000).

use cm_proto::{
    CostPreference, CostTier, MAX_PLACEMENT_FACTORS, TaskSize, TeamPlacementFactor, WorkKind,
    WorkPlatform, WorkerEngine,
};

use super::profile::Learned;
use crate::teams::outcomes::NOT_STRONG;

/// Strong at the kind (能力).
const CAPABILITY: u32 = 35;
/// The cost table (成本).
const COST: u32 = 20;
/// Usage left and load (額度與負載).
const HEADROOM: u32 = 20;
/// Earlier work this task builds on (延續).
const CONTINUITY: u32 = 10;
/// The person's order in the role (排序).
const ORDER: u32 = 10;
/// The platform (`docs/team-dispatch.md`〈分數 P〉): small on purpose, ability still leads.
const PLATFORM: u32 = 5;

pub(in crate::team) const FULL: u32 = 1000;

/// Continuity with a task it did that this one depends on, shares areas with in the same
/// goal, or only shares the goal with.
pub(in crate::team) const DEPENDED_ON: u32 = 1000;
pub(in crate::team) const SAME_AREAS: u32 = 700;
pub(in crate::team) const SAME_GOAL: u32 = 300;

/// The cost part for a member of `tier`, as the team prefers, for a task of `size`.
pub(in crate::team) fn cost(preference: CostPreference, size: TaskSize, tier: CostTier) -> u32 {
    let row: [u32; 3] = match (preference, size) {
        (CostPreference::Saving, TaskSize::Small) => [1000, 500, 100],
        (CostPreference::Saving, TaskSize::Medium) => [800, 1000, 400],
        (CostPreference::Saving, TaskSize::Large) => [400, 1000, 600],
        (CostPreference::Balanced, TaskSize::Small) => [1000, 700, 300],
        (CostPreference::Balanced, TaskSize::Medium) => [500, 1000, 700],
        (CostPreference::Balanced, TaskSize::Large) => [200, 700, 1000],
        (CostPreference::Quality, TaskSize::Small) => [600, 900, 1000],
        (CostPreference::Quality, TaskSize::Medium) => [300, 800, 1000],
        (CostPreference::Quality, TaskSize::Large) => [100, 600, 1000],
    };
    match tier {
        CostTier::Low => row[0],
        CostTier::Medium => row[1],
        CostTier::High => row[2],
    }
}

/// The usage left (per mille) a member needs before a task of `size` comes to it ahead of
/// those with less.
pub(in crate::team) fn need(size: TaskSize) -> u32 {
    match size {
        TaskSize::Small => 0,
        TaskSize::Medium => 100,
        TaskSize::Large => 250,
    }
}

/// The order part of the member at `position` (from 0) of `count`.
pub(in crate::team) fn order(position: usize, count: usize) -> u32 {
    if count <= 1 {
        return FULL;
    }
    let last = count - 1;
    let ahead = last.saturating_sub(position);
    u32::try_from(ahead * 1000 / last).unwrap_or(FULL)
}

/// The load of a member, per mille: the fullest of its assignment, its account's own limit
/// and its agent's concurrency.
pub(in crate::team) fn load(parts: &[(usize, usize)]) -> u32 {
    parts
        .iter()
        .filter(|(_, of)| *of > 0)
        .map(|(running, of)| u32::try_from(running.saturating_mul(1000) / of).unwrap_or(FULL))
        .max()
        .unwrap_or(0)
        .min(FULL)
}

/// What scoring one member knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Facts {
    /// `None` for a task without a kind, which is not scored but still given a reason.
    pub(in crate::team) kind: Option<WorkKind>,
    /// It can do the kind with the model this assignment runs: strong at it, or able by its
    /// record.
    pub(in crate::team) is_capable: bool,
    /// What its record says of the kind once enough tasks count: its C replaces 1000 or 450.
    pub(in crate::team) learned: Option<Learned>,
    pub(in crate::team) tier: CostTier,
    pub(in crate::team) preference: CostPreference,
    pub(in crate::team) size: TaskSize,
    /// Usage left, per mille, and whether it is estimated.
    pub(in crate::team) headroom: u32,
    pub(in crate::team) is_estimate: bool,
    /// Per mille: see [`load`].
    pub(in crate::team) load: u32,
    /// The continuity part, with the task it continues.
    pub(in crate::team) continuity: Option<(u32, String)>,
    pub(in crate::team) position: usize,
    pub(in crate::team) count: usize,
    /// The platform part P, with the platform its reason names (`dispatch::platform::part`).
    pub(in crate::team) platform: (u32, Option<WorkPlatform>),
}

/// One member's score and its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Scored {
    pub(in crate::team) total: u32,
    pub(in crate::team) cost: u32,
    pub(in crate::team) facts: Facts,
}

pub(in crate::team) fn score(facts: Facts) -> Scored {
    let capability = match &facts.learned {
        Some(learned) => learned.capability.min(FULL),
        None if facts.is_capable => FULL,
        None => NOT_STRONG,
    };
    let cost = cost(facts.preference, facts.size, facts.tier);
    let headroom = (7 * facts.headroom.min(FULL) + 3 * (FULL - facts.load.min(FULL))) / 10;
    let continuity = facts.continuity.as_ref().map_or(0, |(part, _)| *part);
    let order = order(facts.position, facts.count);
    let total = CAPABILITY * capability
        + COST * cost
        + HEADROOM * headroom
        + CONTINUITY * continuity
        + ORDER * order
        + PLATFORM * facts.platform.0.min(FULL);
    Scored { total, cost, facts }
}

impl Scored {
    /// Whether its usage left is short of what a task of its size needs.
    pub(in crate::team) fn is_short(&self) -> bool {
        self.facts.headroom < need(self.facts.size)
    }
}

/// What else a placement's reason may say about the member chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::team) struct Context {
    /// It was the only member who could take it.
    pub(in crate::team) is_only: bool,
    /// The task asked for its engine.
    pub(in crate::team) engine: Option<WorkerEngine>,
    /// It came first by the person's order among members scored the same.
    pub(in crate::team) is_owner_order: bool,
    /// It runs nothing of this role while another candidate does.
    pub(in crate::team) is_light: bool,
}

/// Why the member was chosen, most telling first, at most [`MAX_PLACEMENT_FACTORS`].
pub(in crate::team) fn factors(scored: &Scored, context: Context) -> Vec<TeamPlacementFactor> {
    let facts = &scored.facts;
    let percent = u8::try_from(facts.headroom.min(FULL) / 10).unwrap_or(100);
    let reasons = [
        context.is_only.then_some(TeamPlacementFactor::OnlyChoice),
        context
            .engine
            .map(|engine| TeamPlacementFactor::Engine { engine }),
        facts.kind.and_then(|kind| match &facts.learned {
            Some(learned) => learned.is_shown().then_some(TeamPlacementFactor::Record {
                kind,
                first_pass_percent: learned.first_pass_percent,
                tasks: learned.tasks,
            }),
            None => facts
                .is_capable
                .then_some(TeamPlacementFactor::Strength { kind }),
        }),
        facts
            .continuity
            .as_ref()
            .map(|(_, job)| TeamPlacementFactor::Continuity { job: job.clone() }),
        Some(TeamPlacementFactor::Headroom {
            percent,
            is_estimate: facts.is_estimate,
        }),
        (scored.cost == FULL && facts.kind.is_some()).then_some(TeamPlacementFactor::Cost {
            tier: facts.tier,
            preference: facts.preference,
        }),
        facts
            .platform
            .1
            .map(|platform| TeamPlacementFactor::Platform { platform }),
        context
            .is_owner_order
            .then_some(TeamPlacementFactor::OwnerOrder),
        context.is_light.then_some(TeamPlacementFactor::LightLoad),
    ];
    reasons
        .into_iter()
        .flatten()
        .take(MAX_PLACEMENT_FACTORS)
        .collect()
}

/// Whether two sets of areas overlap, as area locks tell it (`areas::overlaps`).
pub(in crate::team) fn areas_overlap(first: &[String], second: &[String]) -> bool {
    super::super::areas::overlaps(first, second)
}
