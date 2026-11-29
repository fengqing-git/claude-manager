//! What each worker's finished team tasks say about it (成績, `docs/team-dispatch.md`〈成績〉):
//! for each worker, model class and kind of work, how many of its tasks were accepted at the
//! first review, in how many rounds and how fast, weighted by age (half after
//! [`OUTCOME_HALF_LIFE_DAYS`]). From [`MIN_OUTCOME_SAMPLE`] tasks on, the scheduler corrects the
//! worker's capability with it.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::teams::TeamMemberRef;
use crate::teams_dispatch::WorkKind;
use crate::teams_profiles::ProfileClass;

/// An outcome weighs half as much after this many days.
pub const OUTCOME_HALF_LIFE_DAYS: u32 = 30;
/// Outcomes a record needs (never decayed) before it counts.
pub const MIN_OUTCOME_SAMPLE: u32 = 3;
/// How many tasks the default capability weighs against the record: C = (default × 5 + s × n) /
/// (5 + n), n the decayed tasks.
pub const OUTCOME_PRIOR_WEIGHT: u32 = 5;
/// The capability (per mille) from which a record makes a worker able to do a kind it is not
/// strong at.
pub const CAPABLE_BY_RECORD: u32 = 600;
/// A record not added to for this many days is dropped (an outcome then weighs under 2%).
pub const OUTCOMES_KEPT_DAYS: u32 = 180;

/// One worker's record for one kind, run on one model class (`teams.outcomes`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamOutcomeStat {
    pub worker: TeamMemberRef,
    /// The class of the model its runs used.
    pub class: ProfileClass,
    pub kind: WorkKind,
    /// Outcomes recorded, not decayed.
    pub tasks: u32,
    /// Accepted at the first review, of the decayed tasks; 0–100.
    pub first_pass_percent: u8,
    /// Rounds a task took, on average, in tenths (10: every task in one round).
    pub rounds_tenths: u32,
    /// How long its accepted tasks ran, on average; absent before one was accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub average_minutes: Option<u32>,
    /// The capability it is scored with for this kind (C, 0–1000); absent below
    /// [`MIN_OUTCOME_SAMPLE`] tasks, when the default (1000 strong, 450 not) applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub capability: Option<u32>,
    /// The kind is among its strengths for this class (the person's, else the class's).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_strong: bool,
    /// Strong, or its record makes it able: at least [`MIN_OUTCOME_SAMPLE`] tasks and a
    /// capability of at least [`CAPABLE_BY_RECORD`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_capable: bool,
    pub updated_at: Timestamp,
}

/// Parameters of `teams.outcomes`: the records of one team's members, or of every worker.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamOutcomesQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub team: Option<String>,
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_record_below_the_sample_has_no_capability() {
        let id = InstanceId::generate();
        let stat = TeamOutcomeStat {
            worker: TeamMemberRef::Account(id),
            class: ProfileClass::ClaudeSonnet,
            kind: WorkKind::Algorithm,
            tasks: 2,
            first_pass_percent: 50,
            rounds_tenths: 15,
            average_minutes: None,
            capability: None,
            is_strong: false,
            is_capable: false,
            updated_at: Timestamp::from_second(1_800_000_000).unwrap(),
        };
        let value = serde_json::to_value(&stat).unwrap();
        assert_eq!(
            value,
            json!({
                "worker": {"account": id.to_string()},
                "class": "claude_sonnet",
                "kind": "algorithm",
                "tasks": 2,
                "firstPassPercent": 50,
                "roundsTenths": 15,
                "updatedAt": "2027-01-15T08:00:00Z",
            })
        );
        let back: TeamOutcomeStat = serde_json::from_value(value).unwrap();
        assert_eq!(back, stat);
        let all: TeamOutcomesQuery = serde_json::from_value(json!({})).unwrap();
        assert_eq!(all.team, None);
    }
}
