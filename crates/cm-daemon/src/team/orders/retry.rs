//! Trying a failed or paused task again once whatever stopped it is fixed: the person's 再試一次
//! (`team.retry`), the main account's `retry` tool, or Claude Manager itself once a helper's
//! sign-in is back (`sign_in.rs`). The same worker goes on in its conversation with a short
//! note on why the last run stopped. It is not a review, so no round is used and no changes
//! are asked for.

use std::sync::Arc;

use cm_model::Language;
use cm_proto::{TeamAttemptCause, TeamHistoryEntry, TeamJob, TeamJobState, TeamRetry, TeamSpeaker};
use jiff::Timestamp;

use super::super::Team;
use super::super::jobs::{Refusal, head_of, refused};
use super::super::note::Note;
use super::super::recovery::MAX_RETRIES;

/// What the worker's next message starts with.
pub(in crate::team) const RETRYING: &str = "[Trying again after the last run stopped]";

/// Times in a row the main account's Claude may try a task again before a run reports or the
/// person tries it: then the person decides, so that a task failing the same way does not keep
/// using its helper's usage.
pub(in crate::team) const MAX_LEADER_RETRIES: usize = 2;

impl Team {
    /// The person's try (再試一次).
    pub(in crate::team) async fn retry(self: &Arc<Self>, id: &str) -> Result<TeamJob, Refusal> {
        self.retry_by(id, Some(TeamSpeaker::User)).await
    }

    /// Queues the task for its worker again, ahead of new tasks of its priority. `by` is the
    /// person (it starts even while its worker rests, and the automatic tries start afresh), the
    /// main account (at most [`MAX_LEADER_RETRIES`] in a row), or `None` for Claude Manager
    /// itself (counted with its other tries, at most [`MAX_RETRIES`]). Refused, with why, while
    /// its worker still may not work on the repository.
    pub(in crate::team) async fn retry_by(
        self: &Arc<Self>,
        id: &str,
        by: Option<TeamSpeaker>,
    ) -> Result<TeamJob, Refusal> {
        if self.is_closing() {
            return Err(refused("Claude Manager is stopping"));
        }
        let has_worktree = {
            let board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            may_retry(entry.job.state).map_err(refused)?;
            !entry.job.worktree.is_empty()
        };
        // Its tries so far, from its history, which a restart keeps; not knowing them, none
        // more is made.
        let history = match by {
            Some(TeamSpeaker::User) => None,
            _ => Some(self.history_entries(id).await),
        };
        if by == Some(TeamSpeaker::Leader) {
            let tries = history
                .as_ref()
                .and_then(|read| read.as_ref().ok())
                .map(|entries| leader_tries(entries));
            if let Some(why) = leader_refusal(tries) {
                return Err(refused(why));
            }
        }
        let automatic = history.map(|read| {
            read.map_or(MAX_RETRIES, |entries| {
                super::super::recovery::automatic_tries(&entries).0
            })
        });
        // A team's task goes to whichever member of its role may take it; an old one must
        // still be allowed to go on with its worker.
        let is_role = self
            .board()
            .get(id)
            .is_some_and(|entry| entry.role().is_some());
        if has_worktree && !is_role {
            self.may_continue(id).await?;
        }
        let is_person = by == Some(TeamSpeaker::User);
        {
            let mut board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            may_retry(entry.job.state).map_err(refused)?;
            if entry.job.cleaned {
                return Err(refused(
                    "the task's worktree was removed, so it cannot go on; hand it out again",
                ));
            }
            if entry.is_cleaning {
                return Err(refused(super::super::clean::CLEANING));
            }
            if by.is_none() && automatic.unwrap_or(entry.retries) >= MAX_RETRIES {
                return Err(refused(
                    "the task was tried again by itself as often as it may",
                ));
            }
            let queue = super::super::roles::place::QueueKey::of(&entry.job);
            let head = head_of(&board, &queue, entry.job.priority);
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            let can_continue = entry.can_continue();
            // Without a conversation it starts over from where its branch got to.
            let from_branch =
                !can_continue && !entry.base.is_empty() && !entry.job.branch.is_empty();
            let message = message(entry.note.as_ref(), can_continue, from_branch);
            entry.pending = Some(match entry.pending.take() {
                Some(pending) => format!("{pending}\n\n{message}"),
                None => message,
            });
            if from_branch {
                entry.order.base_ref = Some(entry.job.branch.clone());
            }
            entry.run_cause = (TeamAttemptCause::Retry, None);
            entry.run_by = by;
            if is_person {
                // The person's try starts the automatic ones afresh, and lets every member of
                // the role that failed on it take it again.
                entry.retries = 0;
                entry.check_ins = 0;
                entry.failed_members.clear();
            } else if by.is_none() {
                entry.retries += 1;
            }
            entry.is_retrying = false;
            entry.job.state = TeamJobState::Queued;
            entry.job.rank = head;
            entry.job.waiting = None;
            entry.job.step = None;
            // What the last run reported is not this run's; the history keeps it.
            entry.job.summary = None;
            entry.note = None;
            // Asked for now by the person: it starts even while its worker rests after the
            // quick failure. Anyone else's try waits out that rest.
            entry.is_handed_now = is_person;
        }
        let job = self
            .change(id, true, |_| {})
            .await
            .ok_or(Refusal::Unknown)?;
        // Failed at the last escalation level: it starts over at the first.
        self.clear_escalation(id, true).await;
        self.add_history(
            id,
            TeamHistoryEntry::Retry(TeamRetry {
                by,
                at: Timestamp::now(),
            }),
        )
        .await;
        // The failure waiting to be told is out of date.
        self.learned(id).await;
        tracing::info!(job = id, by = ?by, "a task is tried again");
        self.schedule().await;
        if let Some(entry) = self.board().get_mut(id) {
            entry.is_handed_now = false;
        }
        Ok(self.job(id).unwrap_or(job))
    }
}

/// The main account's tries in a row: since a run last reported, an acceptance, or the
/// person's own try or review. Its own `send_back` does not start them afresh.
fn leader_tries(entries: &[TeamHistoryEntry]) -> usize {
    entries
        .iter()
        .rev()
        .take_while(|entry| match entry {
            TeamHistoryEntry::Attempt(attempt) => !matches!(
                attempt.outcome,
                TeamJobState::Review | TeamJobState::Done
            ),
            TeamHistoryEntry::Review(review) => {
                review.verdict != cm_proto::TeamVerdict::Accepted
                    && review.by != TeamSpeaker::User
            }
            TeamHistoryEntry::Retry(retry) => retry.by != Some(TeamSpeaker::User),
            _ => true,
        })
        .filter(|entry| {
            matches!(entry, TeamHistoryEntry::Retry(retry) if retry.by == Some(TeamSpeaker::Leader))
        })
        .count()
}

/// Why the main account may not try again after `tries` in a row; not knowing them, it may not.
fn leader_refusal(tries: Option<usize>) -> Option<&'static str> {
    match tries {
        None => Some(
            "Claude Manager could not read the task's history to count your tries; tell the \
             user instead of trying again",
        ),
        Some(tries) if tries >= MAX_LEADER_RETRIES => Some(
            "you tried this task again twice already and it still did not report; tell the user \
             what stops it (get_task and history say why) instead of trying again",
        ),
        Some(_) => None,
    }
}

fn may_retry(state: TeamJobState) -> Result<(), &'static str> {
    match state {
        TeamJobState::Failed | TeamJobState::Paused => Ok(()),
        TeamJobState::Cancelled => Err("the task was cancelled"),
        TeamJobState::Review | TeamJobState::Done => {
            Err("the task finished; send it back with what to change instead")
        }
        TeamJobState::Queued | TeamJobState::ChangesRequested => {
            Err("the task is waiting for its worker already")
        }
        TeamJobState::WaitingAnswer => {
            Err("the task waits for an answer to its question; answer it instead")
        }
        _ => Err("the task is still running"),
    }
}

/// What the worker reads: why the last run stopped, as Claude Manager noted it.
fn message(note: Option<&Note>, can_continue: bool, from_branch: bool) -> String {
    let mut text = format!("{RETRYING}\n\nThe last run stopped before it finished.");
    if let Some(note) = note {
        text.push_str(" Claude Manager noted: ");
        text.push_str(&note.text(Language::En));
    }
    text.push_str("\n\n");
    text.push_str(if can_continue {
        "Continue from where you left off, in the same worktree and branch."
    } else if from_branch {
        "There is no conversation to go on with, so this is a new one; the branch starts from \
         where that run got to. Carry on with the task from there."
    } else {
        "There is no conversation to go on with, so this is a new one. Do the task from the start."
    });
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worker_hears_why_the_last_run_stopped_and_goes_on() {
        let note = Note::SignedOut {
            helper: "Lucky".into(),
        };
        let text = message(Some(&note), true, false);
        assert!(text.starts_with(RETRYING), "{text}");
        assert!(text.contains("Claude Manager noted: Lucky's Claude Code is not signed in."));
        assert!(
            text.ends_with("Continue from where you left off, in the same worktree and branch.")
        );
        assert!(!text.contains("Changes requested"), "{text}");
        let fresh = message(None, false, true);
        assert!(!fresh.contains("noted"), "{fresh}");
        assert!(fresh.contains("the branch starts from where that run got to"));
    }

    #[test]
    fn the_main_accounts_tries_count_until_a_report_an_acceptance_or_the_persons_word() {
        let retry = |by| {
            TeamHistoryEntry::Retry(TeamRetry {
                by,
                at: Timestamp::UNIX_EPOCH,
            })
        };
        let leader = || retry(Some(TeamSpeaker::Leader));
        assert_eq!(leader_tries(&[]), 0);
        assert_eq!(leader_tries(&[leader(), retry(None), leader()]), 2);
        assert_eq!(
            leader_tries(&[leader(), retry(Some(TeamSpeaker::User)), leader()]),
            1,
            "the person's try starts the count afresh"
        );
        let review = TeamHistoryEntry::Review(cm_proto::TeamReview {
            round: 1,
            by: TeamSpeaker::Leader,
            verdict: cm_proto::TeamVerdict::SentBack,
            text: "fix it".into(),
            commit: None,
            at: Timestamp::UNIX_EPOCH,
        });
        assert_eq!(
            leader_tries(&[leader(), leader(), review, leader()]),
            3,
            "its own send_back does not start the count afresh"
        );
        let accepted = |by| {
            TeamHistoryEntry::Review(cm_proto::TeamReview {
                round: 2,
                by,
                verdict: cm_proto::TeamVerdict::Accepted,
                text: String::new(),
                commit: None,
                at: Timestamp::UNIX_EPOCH,
            })
        };
        assert_eq!(
            leader_tries(&[leader(), leader(), accepted(TeamSpeaker::Leader), leader()]),
            1
        );
        let by_person = TeamHistoryEntry::Review(cm_proto::TeamReview {
            round: 1,
            by: TeamSpeaker::User,
            verdict: cm_proto::TeamVerdict::SentBack,
            text: "fix it".into(),
            commit: None,
            at: Timestamp::UNIX_EPOCH,
        });
        assert_eq!(
            leader_tries(&[leader(), leader(), by_person, leader()]),
            1,
            "the person's own review does"
        );
    }

    #[test]
    fn the_main_account_does_not_try_again_when_its_tries_cannot_be_counted() {
        assert!(leader_refusal(None).is_some_and(|why| why.contains("could not read")));
        assert_eq!(leader_refusal(Some(0)), None);
        assert_eq!(leader_refusal(Some(MAX_LEADER_RETRIES - 1)), None);
        assert!(leader_refusal(Some(MAX_LEADER_RETRIES)).is_some());
    }

    #[test]
    fn only_a_failed_or_paused_task_is_tried_again() {
        assert!(may_retry(TeamJobState::Failed).is_ok());
        assert!(may_retry(TeamJobState::Paused).is_ok());
        for state in [
            TeamJobState::Queued,
            TeamJobState::Working,
            TeamJobState::Review,
            TeamJobState::Done,
            TeamJobState::Cancelled,
            TeamJobState::WaitingAnswer,
        ] {
            assert!(may_retry(state).is_err(), "{state:?}");
        }
    }
}
