//! What happens to a task whose run did not get it done, so that nothing waits on a person
//! for what passes by itself (`docs/delegation.md`〈可靠性〉):
//!
//! - a run that fails within its first minute and a half for a reason that tends to pass (the
//!   organization check of a sign-in, the network, an overloaded or failing API) is tried
//!   again, up to [`MAX_RETRIES`] times, while its worker rests 1, 2, 4 … minutes; so is one
//!   that never got to work, however long that took: Claude Code started without its tools, or
//!   git in the shared folder kept taking too long to make its worktree;
//! - a run whose worker went away under it after it had been working (its program died, its
//!   Linux stopped, the network dropped) goes back to the queue and goes on, in the same
//!   conversation when there is one, up to the same number of times;
//! - so does a run stopped for going quiet (`watchdog`), its next run asked to check where
//!   things stand first;
//! - a worker out of its usage quota rests until its limit resets, and the task waits for a
//!   worker (`team/quota`: on a weekly limit its work goes to someone else);
//! - a worker that cannot resume the task's conversation (handed over from an account whose
//!   conversations it cannot see) starts over in the same worktree with a handover brief;
//! - a run that failed for its helper's sign-in goes on once someone signs in again
//!   (`sign_in.rs`), counted with these tries;
//! - once the tries are used up the task fails for the person to look at, and its
//!   conversation hears at once.

use super::note::Note;

/// Times a task is tried again by itself before the person decides.
pub(super) const MAX_RETRIES: u32 = 3;

/// What a run that ended `state` with `note` leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Recovery {
    /// It stays as the run left it.
    Keep,
    /// It failed as it started for a passing reason: queued again, its worker resting.
    Retry(Note),
    /// Its worker went away under it: queued again to go on.
    Requeue(Note),
    /// Its worker is out of quota: queued for a worker; the worker rests until the reset.
    Limited {
        /// The reset as the worker's message said it.
        reset: Option<String>,
        /// The window it named, for an account.
        window: Option<cm_proto::TeamQuotaWindow>,
    },
    /// Out of tries: it fails, saying so.
    GiveUp(Note),
    /// Its worker could not resume its conversation: queued again to start over in the same
    /// worktree with a handover brief.
    Restart(Note),
}

/// What [`plan`] goes by.
pub(super) struct Facts<'a> {
    pub(super) state: cm_proto::TeamJobState,
    pub(super) note: Option<&'a Note>,
    /// It ended soon after it started.
    pub(super) is_quick: bool,
    /// Runs tried again by itself so far, in a row.
    pub(super) retries: u32,
    /// How many of those went on after a run stopped for going quiet.
    pub(super) check_ins: u32,
    /// Tries it gets in a row before it gives up: [`MAX_RETRIES`], or fewer on one member of
    /// a team's role that hands it on after its failures.
    pub(super) max_retries: u32,
}

pub(super) fn plan(facts: &Facts<'_>) -> Recovery {
    use cm_proto::TeamJobState::{Failed, Paused};
    let Some(note) = facts.note else {
        return Recovery::Keep;
    };
    if facts.state == Failed && matches!(note, Note::ConversationMissing { .. }) {
        return Recovery::Restart(note.clone());
    }
    if matches!(facts.state, Failed | Paused) {
        match note {
            Note::UsageLimit { reset, window, .. } => {
                return Recovery::Limited {
                    reset: reset.clone(),
                    window: *window,
                };
            }
            Note::AgentUsageLimit { reset, .. } => {
                return Recovery::Limited {
                    reset: reset.clone(),
                    window: None,
                };
            }
            _ => {}
        }
    }
    // A model the agent refuses stays refused, whatever words its message used.
    if matches!(note, Note::AgentModelRefused { .. }) {
        return Recovery::Keep;
    }
    let reason = reason_of(note);
    // However long getting there took, a run that started without its tools never worked.
    let is_failed_start = is_failed_start(note);
    let is_passing = is_failed_start || is_transient(&reason);
    let is_quick = is_failed_start || facts.is_quick;
    let wants = match facts.state {
        Failed if is_quick && is_passing => Some(true),
        Failed if !is_quick && (is_passing || has_died(note)) => Some(false),
        Paused if matches!(note, Note::HelperStopped { .. } | Note::Unresponsive { .. }) => {
            Some(false)
        }
        _ => None,
    };
    let Some(is_start) = wants else {
        return Recovery::Keep;
    };
    if facts.retries >= facts.max_retries {
        if let Note::Unresponsive {
            helper, minutes, ..
        } = note
            && facts.check_ins > 0
        {
            return Recovery::GiveUp(Note::NoProgress {
                helper: helper.clone(),
                checks: facts.check_ins,
                minutes: *minutes,
            });
        }
        return Recovery::GiveUp(Note::GaveUp {
            attempts: facts.retries + 1,
            reason,
        });
    }
    if is_start {
        Recovery::Retry(Note::Retrying {
            attempt: facts.retries + 2,
            of: facts.max_retries + 1,
            reason,
        })
    } else if matches!(note, Note::Unresponsive { .. }) {
        // Its own note says how long it was quiet and that it is asked to check.
        Recovery::Requeue(note.clone())
    } else {
        Recovery::Requeue(Note::Interrupted { reason })
    }
}

/// The tries Claude Manager made by itself in a row, as the history keeps them (so a restart
/// does not start them afresh, nor does giving up): since a run reported, a review, or the
/// person's try; and how many of them went on after a run stopped for going quiet.
pub(super) fn automatic_tries(entries: &[cm_proto::TeamHistoryEntry]) -> (u32, u32) {
    use cm_proto::{TeamHistoryEntry, TeamJobState, TeamNoteKind, TeamSpeaker};
    let (mut retries, mut check_ins) = (0_u32, 0_u32);
    // Walking back, whether the entry after this one was such a try.
    let mut is_before_try = false;
    for entry in entries.iter().rev() {
        match entry {
            TeamHistoryEntry::Attempt(attempt)
                if matches!(attempt.outcome, TeamJobState::Review | TeamJobState::Done) =>
            {
                break;
            }
            TeamHistoryEntry::Review(_) => break,
            TeamHistoryEntry::Retry(retry) if retry.by == Some(TeamSpeaker::User) => break,
            TeamHistoryEntry::Retry(retry) if retry.by.is_none() => {
                retries = retries.saturating_add(1);
                is_before_try = true;
            }
            TeamHistoryEntry::Attempt(attempt) => {
                if is_before_try && attempt.note_kind == Some(TeamNoteKind::Unresponsive) {
                    check_ins = check_ins.saturating_add(1);
                }
                is_before_try = false;
            }
            _ => {}
        }
    }
    (retries, check_ins)
}

/// What the note says went wrong, in English, without what it says to do: its first
/// sentence.
fn reason_of(note: &Note) -> String {
    let text = match note {
        Note::Retrying { reason, .. }
        | Note::Interrupted { reason }
        | Note::GaveUp { reason, .. } => reason.clone(),
        _ => {
            let text = note.text(cm_model::Language::En);
            match text.split_once(". ") {
                Some((first, _)) => first.to_owned(),
                None => text.trim_end_matches('.').to_owned(),
            }
        }
    };
    super::stream::clean(&text, 300)
}

/// A run Claude Manager ended as it started, before it could work: it counts as a failed start
/// (`MAX_RETRIES`, the worker resting in between) whenever it came.
pub(super) fn is_failed_start(note: &Note) -> bool {
    matches!(note, Note::ToolsMissing { .. }) || is_slow_git(note)
}

/// Git stopped for taking too long while it prepared the branch, after `worktrees.rs` tried
/// again (`git worktree took longer than 10 minutes; tried 3 times, …`, exactly as it says
/// it): the shared folder was slow, which passes once the computer is less busy.
fn is_slow_git(note: &Note) -> bool {
    matches!(note, Note::BranchFailed { problem } if super::worktrees::is_too_slow(problem))
}

/// A run that ended with nothing to report because its program or Linux went away.
fn has_died(note: &Note) -> bool {
    matches!(
        note,
        Note::NoReport { .. } | Note::AgentNoReport { .. } | Note::HelperStopped { .. }
    )
}

/// Words of failures that tend to pass by themselves: the organization check of a sign-in,
/// the network, an overloaded or failing server.
pub(super) fn is_transient(said: &str) -> bool {
    const PASSING: [&str; 30] = [
        "unable to verify organization",
        "rate_limit_error",
        "rate limit exceeded",
        "too many requests",
        "api error: 429",
        "econnreset",
        "etimedout",
        "econnrefused",
        "enotfound",
        "eai_again",
        "socket hang up",
        "network error",
        "network is unreachable",
        "fetch failed",
        "connection error",
        "connection reset",
        "connection refused",
        "connection closed",
        "stream disconnected",
        "error sending request",
        "timed out",
        "overloaded",
        "internal server error",
        "bad gateway",
        "service unavailable",
        "gateway timeout",
        "temporarily unavailable",
        "try again later",
        "api error: 5",
        "api error: 529",
    ];
    let lowered = said.to_lowercase();
    PASSING.iter().any(|phrase| lowered.contains(phrase))
        || ["500", "502", "503", "504", "529"].iter().any(|code| {
            lowered.contains(&format!("status {code}"))
                || lowered.contains(&format!("status code {code}"))
                || lowered.contains(&format!("http {code}"))
        })
}

#[cfg(test)]
mod tests {
    use cm_proto::{TeamHistoryEntry, TeamJobState, TeamNoteKind, TeamRetry, TeamSpeaker};
    use jiff::Timestamp;

    use super::*;

    fn ran(outcome: TeamJobState, note_kind: Option<TeamNoteKind>) -> TeamHistoryEntry {
        TeamHistoryEntry::Attempt(Box::new(cm_proto::TeamAttempt {
            worker: cm_proto::TeamWorker {
                helper: None,
                agent: None,
                name: "Lucky".into(),
            },
            cause: cm_proto::TeamAttemptCause::Task,
            answers: None,
            by: None,
            session: None,
            branch: String::new(),
            base: String::new(),
            head: None,
            started_at: Timestamp::UNIX_EPOCH,
            ended_at: Timestamp::UNIX_EPOCH,
            outcome,
            note: None,
            note_kind,
            report: None,
            changed_files: None,
            diff_stat: None,
            commits: Vec::new(),
            worked_seconds: 0,
            tokens: None,
        }))
    }

    fn retry(by: Option<TeamSpeaker>) -> TeamHistoryEntry {
        TeamHistoryEntry::Retry(TeamRetry {
            by,
            at: Timestamp::UNIX_EPOCH,
        })
    }

    #[test]
    fn its_own_tries_are_counted_from_the_history_until_a_report_or_the_persons_try() {
        use TeamJobState::{Failed, Paused, Review};
        let quiet = Some(TeamNoteKind::Unresponsive);
        assert_eq!(automatic_tries(&[]), (0, 0));
        let tries = [
            ran(Review, None),
            ran(Paused, quiet),
            retry(None),
            ran(Failed, None),
            retry(Some(TeamSpeaker::Leader)),
            ran(Failed, None),
            retry(None),
            ran(Failed, None),
        ];
        assert_eq!(
            automatic_tries(&tries),
            (2, 1),
            "since the report; the main account's try neither counts nor starts afresh"
        );
        let mut after_giving_up = tries.to_vec();
        after_giving_up.push(retry(None));
        assert_eq!(
            automatic_tries(&after_giving_up).0,
            3,
            "giving up forgets none"
        );
        after_giving_up.push(retry(Some(TeamSpeaker::User)));
        assert_eq!(
            automatic_tries(&after_giving_up),
            (0, 0),
            "the person's try does"
        );
    }

    fn facts(state: TeamJobState, note: &Note, is_quick: bool, retries: u32) -> Recovery {
        plan(&Facts {
            state,
            note: Some(note),
            is_quick,
            retries,
            check_ins: 0,
            max_retries: MAX_RETRIES,
        })
    }

    #[test]
    fn a_refused_model_is_never_tried_again_by_itself() {
        let note = Note::AgentModelRefused {
            agent: "Codex".into(),
            model: "gpt-6.1-sol".into(),
            reason: "Service temporarily unavailable: try again later (model_not_found)".into(),
            instead: None,
            was_default: true,
        };
        for retries in [0, 1] {
            assert_eq!(
                facts(TeamJobState::Failed, &note, true, retries),
                Recovery::Keep
            );
        }
    }

    #[test]
    fn a_passing_failure_at_the_start_is_tried_again_three_times() {
        let note = Note::ReportedError {
            line: "Unable to verify organization for the current authentication token".into(),
        };
        let Recovery::Retry(Note::Retrying {
            attempt,
            of,
            reason,
        }) = facts(TeamJobState::Failed, &note, true, 0)
        else {
            panic!("tried again");
        };
        assert_eq!((attempt, of), (2, 4));
        assert!(reason.contains("Unable to verify organization"), "{reason}");
        assert!(matches!(
            facts(TeamJobState::Failed, &note, true, 2),
            Recovery::Retry(Note::Retrying { attempt: 4, .. })
        ));
        assert_eq!(
            facts(TeamJobState::Failed, &note, true, 3),
            Recovery::GiveUp(Note::GaveUp {
                attempts: 4,
                reason: reason.clone(),
            })
        );
        // The note it fails with in the end says what went wrong, not "retrying".
        let retried = Note::Retrying {
            attempt: 4,
            of: 4,
            reason: reason.clone(),
        };
        assert_eq!(
            facts(TeamJobState::Failed, &retried, true, 3),
            Recovery::GiveUp(Note::GaveUp {
                attempts: 4,
                reason
            })
        );
    }

    #[test]
    fn network_and_server_errors_pass_but_other_failures_do_not() {
        for said in [
            "API Error: 529 {\"type\":\"overloaded_error\"}",
            "API Error: 500 Internal server error",
            "request failed with status code 503",
            "stream disconnected before completion: error sending request",
            "TypeError: fetch failed",
            "read ECONNRESET",
        ] {
            assert!(is_transient(said), "{said}");
        }
        for said in [
            "Invalid model name",
            "TypeError: x is undefined",
            "Please run /login",
            "exit code 1",
        ] {
            assert!(!is_transient(said), "{said}");
        }
        let signed_out = Note::SignedOut {
            helper: "Lucky".into(),
        };
        assert_eq!(
            facts(TeamJobState::Failed, &signed_out, true, 0),
            Recovery::Keep,
            "signing in is the person's to do"
        );
        let deterministic = Note::NoReport {
            code: "1".into(),
            reason: Some("SyntaxError: bad config".into()),
        };
        assert_eq!(
            facts(TeamJobState::Failed, &deterministic, true, 0),
            Recovery::Keep,
            "an early failure that does not pass is not tried again"
        );
    }

    #[test]
    fn a_worker_that_went_away_while_working_goes_on() {
        let died = Note::NoReport {
            code: "137".into(),
            reason: None,
        };
        assert!(matches!(
            facts(TeamJobState::Failed, &died, false, 0),
            Recovery::Requeue(Note::Interrupted { .. })
        ));
        let network = Note::AgentReportedError {
            agent: "Codex".into(),
            line: "stream disconnected before completion".into(),
        };
        assert!(matches!(
            facts(TeamJobState::Failed, &network, false, 1),
            Recovery::Requeue(_)
        ));
        let stopped = Note::HelperStopped {
            helper: "Lucky".into(),
        };
        assert!(matches!(
            facts(TeamJobState::Paused, &stopped, false, 0),
            Recovery::Requeue(_)
        ));
        assert!(matches!(
            facts(TeamJobState::Paused, &stopped, false, 3),
            Recovery::GiveUp(_)
        ));
        let hung = Note::Unresponsive {
            helper: "Codex".into(),
            minutes: 20,
            step: None,
        };
        assert_eq!(
            facts(TeamJobState::Paused, &hung, false, 0),
            Recovery::Requeue(hung.clone()),
            "a hung worker's task goes on, saying why"
        );
        let paused = Note::Paused {
            step: None,
            host_jobs: Vec::new(),
        };
        assert_eq!(
            facts(TeamJobState::Paused, &paused, false, 0),
            Recovery::Keep,
            "a pause someone asked for stays"
        );
    }

    #[test]
    fn a_worker_that_stays_quiet_after_its_check_ins_needs_the_person() {
        let hung = Note::Unresponsive {
            helper: "Codex".into(),
            minutes: 45,
            step: Some("Bash cargo test".into()),
        };
        let given_up = |check_ins| {
            plan(&Facts {
                state: TeamJobState::Paused,
                note: Some(&hung),
                is_quick: false,
                retries: MAX_RETRIES,
                check_ins,
                max_retries: MAX_RETRIES,
            })
        };
        let Recovery::GiveUp(note) = given_up(3) else {
            panic!("out of tries");
        };
        assert_eq!(
            note,
            Note::NoProgress {
                helper: "Codex".into(),
                checks: 3,
                minutes: 45,
            }
        );
        assert_eq!(
            note.text(cm_model::Language::En),
            "Codex showed no progress again after Claude Manager asked it 3 times to check \
             where things stand and continue: the last run gave no output for 45 minutes and \
             was stopped. Check Codex, then try the task again or reassign it."
        );
        assert_eq!(note.kind(), cm_proto::TeamNoteKind::GaveUp);
        // Tries used up by other causes, then a first quiet run: it was never asked to check.
        assert!(matches!(given_up(0), Recovery::GiveUp(Note::GaveUp { .. })));
    }

    #[test]
    fn a_worktree_that_kept_taking_too_long_is_tried_again_like_a_failed_start() {
        let slow = Note::BranchFailed {
            problem: "git worktree took longer than 10 minutes; tried 3 times, the last for 600 \
                      seconds, with 2 worktrees being made at once"
                .into(),
        };
        assert!(is_failed_start(&slow));
        let Recovery::Retry(Note::Retrying {
            attempt,
            of,
            reason,
        }) = facts(TeamJobState::Failed, &slow, false, 0)
        else {
            panic!("tried again, though making the worktree took half an hour");
        };
        assert_eq!((attempt, of), (2, 4));
        assert!(
            reason.starts_with("git worktree took longer than"),
            "{reason}"
        );
        assert!(matches!(
            facts(TeamJobState::Failed, &slow, false, MAX_RETRIES),
            Recovery::GiveUp(Note::GaveUp { attempts: 4, .. })
        ));
        for problem in [
            "git worktree add failed with exit code 128: fatal: invalid reference",
            "the build took longer than expected",
            "git worktree add failed: fatal: lock took longer than expected; tried 3 times",
            "git status took longer than a minute",
        ] {
            let other = Note::BranchFailed {
                problem: problem.into(),
            };
            assert!(!is_failed_start(&other), "{problem}");
            assert_eq!(
                facts(TeamJobState::Failed, &other, false, 0),
                Recovery::Keep,
                "{problem}"
            );
        }
    }

    #[test]
    fn a_worker_out_of_quota_rests_and_the_task_waits() {
        let limited = Note::AgentUsageLimit {
            agent: "Codex".into(),
            reset: Some("in 2 hours".into()),
        };
        assert_eq!(
            facts(TeamJobState::Failed, &limited, false, 3),
            Recovery::Limited {
                reset: Some("in 2 hours".into()),
                window: None,
            },
            "it does not count as a failed try"
        );
    }
}
