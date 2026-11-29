//! `teams.outcomes`: each worker's record (成績, `docs/team-dispatch.md`〈成績〉) per model class and
//! kind, and the whole-number arithmetic the scheduler scores with. Part A3 records outcomes
//! (`crate::team::outcomes`) and scores with [`Record::capability`]; 監工's `roles` tool and the
//! app read them through [`read`].

use std::collections::BTreeSet;

use cm_proto::{
    ApiError, CAPABLE_BY_RECORD, MIN_OUTCOME_SAMPLE, OUTCOME_PRIOR_WEIGHT, ProfileClass,
    TeamMemberRef, TeamOutcomeStat, TeamOutcomesQuery, TeamProfileCustom, WorkKind,
};
use cm_store::{OUTCOME_UNIT, TeamOutcomeRecord};
use jiff::Timestamp;

use super::convert::{from_word, member_ref};
use super::validate;
use crate::daemon::Daemon;
use crate::store_handle::StoreHandle;

/// The capability part of a worker strong at a kind, before its record (Phase 1's).
pub(crate) const STRONG: u32 = 1000;
/// …and of one that is not.
pub(crate) const NOT_STRONG: u32 = 450;

/// What a worker's record for one class and kind says, decayed to a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Record {
    /// Outcomes recorded, never decayed.
    pub(crate) count: u32,
    /// Decayed tasks, in thousandths: n of C's formula.
    pub(crate) weight: i64,
    /// Accepted at the first review, per mille of the decayed tasks.
    pub(crate) first_pass: u32,
    /// 1000 × tasks / rounds (1000 when every task took one round), per mille.
    pub(crate) rounds_part: u32,
    pub(crate) rounds_tenths: u32,
    pub(crate) average_minutes: Option<u32>,
}

impl Record {
    pub(crate) fn of(stored: &TeamOutcomeRecord, now: Timestamp) -> Self {
        let decayed = stored.decayed_to(now);
        let tasks = decayed.tasks.max(0);
        let per_mille = |part: i64, whole: i64| {
            if whole <= 0 {
                0
            } else {
                u32::try_from((i128::from(part.max(0)) * 1000 / i128::from(whole)).min(1000))
                    .unwrap_or(1000)
            }
        };
        let rounds_part = if decayed.rounds <= 0 {
            1000
        } else {
            per_mille(tasks, decayed.rounds)
        };
        let rounds_tenths = if tasks == 0 {
            0
        } else {
            u32::try_from(
                (i128::from(decayed.rounds.max(0)) * 10 + i128::from(tasks) / 2)
                    / i128::from(tasks),
            )
            .unwrap_or(u32::MAX)
        };
        let average_minutes = (decayed.accepted > 0).then(|| {
            let seconds = i128::from(decayed.seconds.max(0)) * i128::from(OUTCOME_UNIT)
                / i128::from(decayed.accepted);
            u32::try_from((seconds + 30) / 60).unwrap_or(u32::MAX)
        });
        Self {
            count: decayed.count,
            weight: tasks,
            first_pass: per_mille(decayed.first_pass, tasks),
            rounds_part,
            rounds_tenths,
            average_minutes,
        }
    }

    /// s = (7 × first-pass rate + 3 × 1000 / average rounds) / 10, per mille.
    pub(crate) fn score(&self) -> u32 {
        (7 * self.first_pass + 3 * self.rounds_part) / 10
    }

    /// C = (default × 5 + s × n) / (5 + n), n the decayed tasks; `None` below
    /// [`MIN_OUTCOME_SAMPLE`] outcomes, when `default` stands as it is.
    pub(crate) fn capability(&self, default: u32) -> Option<u32> {
        if self.count < MIN_OUTCOME_SAMPLE {
            return None;
        }
        let prior = i128::from(OUTCOME_PRIOR_WEIGHT) * i128::from(OUTCOME_UNIT);
        let weight = i128::from(self.weight.max(0));
        let total =
            (i128::from(default) * prior + i128::from(self.score()) * weight) / (prior + weight);
        Some(u32::try_from(total).unwrap_or(STRONG))
    }

    /// Able to do the kind: strong at it, or a record of at least [`CAPABLE_BY_RECORD`] over
    /// enough tasks.
    pub(crate) fn is_capable(&self, is_strong: bool) -> bool {
        is_strong
            || self
                .capability(NOT_STRONG)
                .is_some_and(|capability| capability >= CAPABLE_BY_RECORD)
    }

    /// The share accepted at the first review, in percent, for a placement's `record` reason.
    pub(crate) fn first_pass_percent(&self) -> u8 {
        u8::try_from(self.first_pass / 10).unwrap_or(100)
    }
}

pub(crate) async fn outcomes(
    daemon: &Daemon,
    params: TeamOutcomesQuery,
) -> Result<Vec<TeamOutcomeStat>, ApiError> {
    let members = match &params.team {
        Some(team) => {
            validate::team_id(team)?;
            let team = daemon
                .teams
                .get(team)
                .ok_or_else(|| super::team_not_found(team))?;
            Some(
                team.roles
                    .iter()
                    .flat_map(|role| role.members.iter().map(|member| member.worker.clone()))
                    .collect::<BTreeSet<_>>(),
            )
        }
        None => None,
    };
    read(&daemon.store, members.as_ref(), Timestamp::now()).await
}

/// The records of every worker on this computer (of `members` only, when given), decayed to
/// `now`: workers as `teams.profiles` lists them, then by class and kind. A record of a worker
/// that is gone, or naming a class or kind this daemon does not know, is left out.
pub(crate) async fn read(
    store: &StoreHandle,
    members: Option<&BTreeSet<TeamMemberRef>>,
    now: Timestamp,
) -> Result<Vec<TeamOutcomeStat>, ApiError> {
    let known = super::profiles::known(store).await?;
    let records = store.call(|store| store.team_outcomes()).await?;
    let mut stats: Vec<(usize, TeamOutcomeStat)> = records
        .iter()
        .filter_map(|record| {
            let worker = member_ref(&record.worker);
            if members.is_some_and(|members| !members.contains(&worker)) {
                return None;
            }
            let position = known.iter().position(|(facts, _)| facts.worker == worker)?;
            let custom = known[position].1.as_ref();
            Some((position, stat_view(record, custom, now)?))
        })
        .collect();
    stats.sort_by_key(|(position, stat)| {
        (
            *position,
            ProfileClass::ALL
                .iter()
                .position(|class| *class == stat.class),
            WorkKind::ALL.iter().position(|kind| *kind == stat.kind),
        )
    });
    Ok(stats.into_iter().map(|(_, stat)| stat).collect())
}

/// One record as the protocol says it, decayed to `now`; `custom` is the person's setting of
/// the worker's profile (its strengths stand for every class).
pub(crate) fn stat_view(
    record: &TeamOutcomeRecord,
    custom: Option<&TeamProfileCustom>,
    now: Timestamp,
) -> Option<TeamOutcomeStat> {
    let class: ProfileClass = from_word(&record.class)?;
    let kind: WorkKind = from_word(&record.kind)?;
    let is_strong = match custom.and_then(|custom| custom.strengths.as_ref()) {
        Some(strengths) => strengths.contains(&kind),
        None => class.strengths().contains(&kind),
    };
    let read = Record::of(record, now);
    Some(TeamOutcomeStat {
        worker: member_ref(&record.worker),
        class,
        kind,
        tasks: read.count,
        first_pass_percent: read.first_pass_percent(),
        rounds_tenths: read.rounds_tenths,
        average_minutes: read.average_minutes,
        capability: read.capability(if is_strong { STRONG } else { NOT_STRONG }),
        is_strong,
        is_capable: read.is_capable(is_strong),
        updated_at: record.updated_at,
    })
}

#[cfg(test)]
#[path = "outcomes_tests.rs"]
mod tests;
