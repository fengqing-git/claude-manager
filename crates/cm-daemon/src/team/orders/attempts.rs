//! One run as the task's history keeps it (`TeamAttempt`): who worked, why the run started,
//! the conversation, the branch's range, the report and what changed.

use cm_proto::{TeamAttempt, TeamAttemptCause, TeamJobState, TeamWorker};
use jiff::Timestamp;

use super::super::board::Entry;
use super::super::git::Outcome;
use super::super::report;

/// How a run ended, for its history entry.
pub(in crate::team) struct RunEnd<'a> {
    pub(in crate::team) state: TeamJobState,
    /// In English.
    pub(in crate::team) note: Option<String>,
    pub(in crate::team) note_kind: Option<cm_proto::TeamNoteKind>,
    pub(in crate::team) report: Option<&'a str>,
    pub(in crate::team) outcome: Option<&'a Outcome>,
    /// When the run ended.
    pub(in crate::team) now: Timestamp,
    /// How long it ran.
    pub(in crate::team) worked: std::time::Duration,
}

/// The run that `entry` (still as it was while running) just ended.
pub(in crate::team) fn attempt(entry: &Entry, end: RunEnd<'_>) -> TeamAttempt {
    let (cause, answers) = entry.run_cause;
    let outcome = end.outcome.or(entry.outcome.as_ref());
    let started_at = entry.job.run_started_at.unwrap_or(end.now);
    TeamAttempt {
        worker: TeamWorker {
            helper: entry.job.helper,
            agent: entry.job.agent.clone(),
            name: entry.job.helper_name.clone(),
        },
        cause,
        answers,
        by: entry.run_by.filter(|_| cause == TeamAttemptCause::Retry),
        session: entry.session.clone(),
        branch: entry.job.branch.clone(),
        base: entry.base.clone(),
        head: outcome
            .and_then(|outcome| outcome.commits.last())
            .and_then(|line| line.split_whitespace().next())
            .map(str::to_owned),
        started_at,
        ended_at: end.now,
        outcome: end.state,
        note: end.note,
        note_kind: end.note_kind,
        report: end.report.map(report::returned),
        changed_files: outcome.and_then(|outcome| outcome.changed_files),
        diff_stat: outcome
            .map(|outcome| outcome.diff_stat.clone())
            .filter(|stat| !stat.trim().is_empty()),
        commits: outcome
            .map(|outcome| outcome.commits.clone())
            .unwrap_or_default(),
        worked_seconds: end.worked.as_secs(),
        tokens: entry.run_tokens,
    }
}
