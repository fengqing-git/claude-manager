//! Cross review between engines and escalation (`docs/team-dispatch.md`〈交叉審查〉〈逐級升級〉),
//! and what a team task carries of them, of its merge and of what it integrates
//! ([`TeamJobFlow`], flattened into `TeamJobPlace`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team_orders::TeamWorker;
use crate::teams::TeamMemberName;
use crate::teams_integration::{TeamIntegrates, TeamMergeItem};

/// Review rounds one task gets from its reviewer; after the last `changes` it goes to 監工.
pub const MAX_REVIEW_ROUNDS: u32 = 3;
/// Most findings one verdict carries.
pub const MAX_REVIEW_FINDINGS: usize = 20;
/// Longest finding, in characters.
pub const MAX_FINDING_CHARS: usize = 500;
/// Longest verdict summary, in characters.
pub const MAX_REVIEW_SUMMARY_CHARS: usize = 300;
/// A change of at most this many lines (added and removed) gets a `small` review task.
pub const REVIEW_SMALL_LINES: u32 = 300;
/// Rejections of one member, in a row, that move a task one escalation level up.
pub const ESCALATE_AFTER_REJECTIONS: u32 = 2;
/// The highest level Claude Manager reaches by itself: the task fails and 監工 re-plans it.
pub const MAX_ESCALATION_LEVEL: u8 = 3;
/// How an agent without the team tools gives its verdict: the last line of its report.
pub const VERDICT_PREFIX: &str = "VERDICT:";

/// What a reviewer concluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamReviewVerdict {
    Pass,
    Changes,
}

/// One thing a reviewer found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamReviewFinding {
    /// At most [`MAX_FINDING_CHARS`].
    pub text: String,
    /// The file it is about, relative to the repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub line: Option<u32>,
}

/// A task under cross review (`TeamJobPlace::review`): who reviews it, in which round, and
/// the latest verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamReviewLink {
    pub reviewer: TeamMemberName,
    /// The review task of the current round, while it is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub job: Option<String>,
    /// 1 to [`MAX_REVIEW_ROUNDS`].
    pub round: u32,
    /// The latest round's verdict, once given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub verdict: Option<TeamReviewVerdict>,
    /// No member of another engine could review it: one of the same engine does.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub same_engine: bool,
    pub at: Timestamp,
}

/// What a review task reviews (`TeamJobPlace::reviews`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamReviewTarget {
    pub job: String,
    pub round: u32,
}

/// How one round of cross review ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamCrossReviewOutcome {
    Pass,
    /// Sent back to the task's member (`by: reviewer`).
    Changes,
    /// Nobody could review it; 監工 reviews it as before.
    Skipped,
    /// The reviewer gave no verdict, even when asked again; 監工 reviews it as before.
    NoVerdict,
}

/// A `cross_review` history entry, on the task reviewed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamCrossReview {
    pub round: u32,
    pub outcome: TeamCrossReviewOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reviewer: Option<TeamWorker>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub same_engine: bool,
    /// At most [`MAX_REVIEW_SUMMARY_CHARS`]; the reviewer's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    /// At most [`MAX_REVIEW_FINDINGS`]; the reviewer's words.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamReviewFinding>>"))]
    pub findings: Vec<TeamReviewFinding>,
    /// The review task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub job: Option<String>,
    pub at: Timestamp,
}

/// Parameters of the members' `review_verdict` tool, in a review task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamReviewVerdictInput {
    pub verdict: TeamReviewVerdict,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<TeamReviewFinding>>"))]
    pub findings: Vec<TeamReviewFinding>,
}

/// A task's escalation (`TeamJobPlace::escalation`): its level and the rejections counted at
/// it. Level 1 is its first member; 2 another member of the role; 3 it failed and 監工
/// re-plans it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamEscalation {
    /// 1 to [`MAX_ESCALATION_LEVEL`].
    pub level: u8,
    /// Rejections of the current member at this level: 監工's or the person's `send_back`, a
    /// cross review's `changes`, a check that failed the same way `checkRounds` times.
    pub rejections: u32,
    /// The member it moved away from at the last level change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub from: Option<TeamMemberName>,
    pub at: Timestamp,
}

/// An `escalated` history entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamEscalated {
    /// The level reached: 2 (another member) or 3 (failed).
    pub level: u8,
    /// Rejections of `from` that led to it.
    pub rejections: u32,
    pub from: TeamWorker,
    pub at: Timestamp,
}

/// What phase 2 keeps on a team task, flattened into `TeamJobPlace`: its merge into the goal's
/// integration branch, its cross review, what it reviews, its escalation and what it
/// integrates. Each is left out when there is none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJobFlow {
    /// Accepted in a goal: where it stands in the merge queue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub merge: Option<TeamMergeItem>,
    /// Under (or after) cross review: by whom, which round, the verdict.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub review: Option<TeamReviewLink>,
    /// A review task: the task it reviews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reviews: Option<TeamReviewTarget>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub escalation: Option<TeamEscalation>,
    /// An integration task: the merge it resolves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub integrates: Option<TeamIntegrates>,
}

impl TeamJobFlow {
    /// Nothing of phase 2 on the task.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The verdict an agent without the team tools wrote: the last non-empty line of its report is
/// `VERDICT: PASS` or `VERDICT: CHANGES` (any case). The list items (`- `, `* `) right before
/// it, back to the first line that is not one, are its findings, at most
/// [`MAX_REVIEW_FINDINGS`] (the last ones), each cut to [`MAX_FINDING_CHARS`].
pub fn written_verdict(report: &str) -> Option<(TeamReviewVerdict, Vec<TeamReviewFinding>)> {
    let mut lines = report
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let last = lines.next_back()?;
    let said = last
        .get(..VERDICT_PREFIX.len())
        .filter(|head| head.eq_ignore_ascii_case(VERDICT_PREFIX))
        .map(|_| last[VERDICT_PREFIX.len()..].trim())?;
    let verdict = if said.eq_ignore_ascii_case("pass") {
        TeamReviewVerdict::Pass
    } else if said.eq_ignore_ascii_case("changes") {
        TeamReviewVerdict::Changes
    } else {
        return None;
    };
    let mut findings: Vec<TeamReviewFinding> = lines
        .rev()
        .map_while(|line| line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .take(MAX_REVIEW_FINDINGS)
        .map(|text| TeamReviewFinding {
            text: text.chars().take(MAX_FINDING_CHARS).collect(),
            file: None,
            line: None,
        })
        .collect();
    findings.reverse();
    Some((verdict, findings))
}

#[cfg(test)]
#[path = "teams_review_tests.rs"]
mod tests;
