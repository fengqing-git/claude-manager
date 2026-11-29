//! After a background review: what it cost goes in each task's timeline, clients see how it
//! ended, a failure waits before the next try, and news it took but could not act on waits
//! again.

use std::time::Duration;

use cm_proto::{
    TeamAcceptanceReason, TeamAcceptanceState, TeamJobItem, TeamNotificationKind, TeamTokens,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::look::is_awaiting_review;
use super::run::{Batch, Ended, Stop, Usage, Why};
use super::told;
use crate::team::Team;

const FIRST_RETRY: Duration = Duration::from_secs(5 * 60);
const MAX_RETRY: Duration = Duration::from_secs(2 * 60 * 60);
/// Signing in again or a limit resetting takes a while.
const ACCOUNT_RETRY: Duration = Duration::from_secs(30 * 60);
/// A conversation that is gone stays gone, unless conversation sync brings it back.
const LOST_RETRY: Duration = Duration::from_secs(6 * 60 * 60);
/// Its Linux stopping is waited for as a hold; this only keeps a quick restart from racing.
const STOPPED_RETRY: Duration = Duration::from_secs(60);

impl Team {
    /// Claude Code resumed the conversation with the message: its news was delivered.
    pub(super) async fn taken(&self, batch: &Batch) {
        let ids = batch.notes.iter().map(|note| note.id).collect();
        self.notified(ids).await;
    }

    pub(super) async fn reviewed(&self, batch: &Batch, ended: Ended) {
        let leader = &batch.leader_name;
        let (state, note, is_restored) = match &ended {
            Ended::Reviewed(_) => (TeamAcceptanceState::Done, None, false),
            Ended::Failed { why, is_taken, .. } => (
                TeamAcceptanceState::Failed,
                Some(why.text(leader)),
                *is_taken,
            ),
            // The person has the conversation and what the review did in it so far.
            Ended::Stopped {
                why: Stop::Handover,
                ..
            } => (
                TeamAcceptanceState::Done,
                Some("The conversation was opened, so the review goes on there.".to_owned()),
                false,
            ),
            Ended::Stopped {
                why: Stop::Shutdown,
                is_taken,
            } => (
                TeamAcceptanceState::Failed,
                Some("Claude Manager stopped; it is tried again.".to_owned()),
                *is_taken,
            ),
            Ended::Stopped {
                why: Stop::Ended, ..
            } => (
                TeamAcceptanceState::Failed,
                Some("The conversation was deleted.".to_owned()),
                false,
            ),
        };
        let jobs = batch.jobs();
        let timeline = timeline(leader, &ended);
        let is_error = matches!(ended, Ended::Failed { .. });
        for job in &jobs {
            self.record(
                job,
                [TeamJobItem::Notice {
                    text: timeline.clone(),
                    is_error,
                }],
            );
            self.flush_live(job).await;
        }
        let now = Instant::now();
        let started_at = {
            let mut state = self.acceptance();
            let known = state
                .conversations
                .entry(batch.conversation.clone())
                .or_default();
            known.stop = None;
            match &ended {
                Ended::Reviewed(_) => {
                    known.memory.failures = 0;
                    known.memory.retry_at = None;
                }
                Ended::Failed { why, .. } => {
                    known.memory.failures = known.memory.failures.saturating_add(1);
                    known.memory.retry_at = Some(now + retry_after(why, known.memory.failures));
                }
                Ended::Stopped { .. } => {}
            }
            known.started_at.take()
        };
        let mut acceptance = told(batch.leader, &batch.conversation, state);
        acceptance.jobs = jobs;
        acceptance.started_at = started_at;
        acceptance.ended_at = Some(Timestamp::now());
        acceptance.note = note;
        if state == TeamAcceptanceState::Failed {
            acceptance.reason = Some(TeamAcceptanceReason::FailedRetry);
        }
        let usage = match &ended {
            Ended::Reviewed(usage) | Ended::Failed { usage, .. } => Some(*usage),
            Ended::Stopped { .. } => None,
        };
        if let Some(usage) = usage {
            acceptance.worked_seconds = Some(usage.took.as_secs());
            acceptance.tokens = usage
                .input_tokens
                .zip(usage.output_tokens)
                .map(|(input, output)| TeamTokens { input, output });
        }
        self.set_acceptance(acceptance);
        log(batch, &ended);
        if is_restored {
            self.restore(batch).await;
        }
        self.wake_reviews();
    }

    /// News of tasks still waiting for review goes back to wait for the next try.
    async fn restore(&self, batch: &Batch) {
        for note in &batch.notes {
            let is_waiting = note.kind == TeamNotificationKind::Finished
                && self
                    .board()
                    .get(&note.job)
                    .is_some_and(|entry| is_awaiting_review(entry.job.state));
            if is_waiting {
                self.notify(&note.job, note.kind, &note.text).await;
            }
        }
    }
}

fn retry_after(why: &Why, failures: u32) -> Duration {
    match why {
        Why::NoConversation => LOST_RETRY,
        Why::SignedOut | Why::UsageLimit(_) => ACCOUNT_RETRY,
        Why::AccountStopped => STOPPED_RETRY,
        Why::DidNotStart(_) | Why::TimedOut | Why::Reported(_) | Why::Exited { .. } => {
            let doubled = FIRST_RETRY.saturating_mul(1 << failures.saturating_sub(1).min(8));
            doubled.min(MAX_RETRY)
        }
    }
}

fn log(batch: &Batch, ended: &Ended) {
    let (leader, conversation) = (&batch.leader, &batch.conversation);
    match ended {
        Ended::Reviewed(usage) => tracing::info!(
            %leader,
            conversation,
            seconds = usage.took.as_secs(),
            input_tokens = usage.input_tokens,
            output_tokens = usage.output_tokens,
            "a background review ended"
        ),
        Ended::Failed {
            why,
            is_taken,
            usage,
        } => tracing::warn!(
            %leader,
            conversation,
            why = ?why,
            is_taken,
            seconds = usage.took.as_secs(),
            input_tokens = usage.input_tokens,
            output_tokens = usage.output_tokens,
            "a background review failed"
        ),
        Ended::Stopped { why, is_taken } => tracing::info!(
            %leader,
            conversation,
            why = ?why,
            is_taken,
            "a background review stopped"
        ),
    }
}

/// What a task's timeline says of the review, in English like its other notes.
fn timeline(leader: &str, ended: &Ended) -> String {
    match ended {
        Ended::Reviewed(usage) => format!(
            "{leader}'s conversation reviewed this in the background: {}.",
            cost(usage)
        ),
        Ended::Failed {
            why,
            is_taken: true,
            usage,
        } => format!(
            "{leader}'s background review stopped early ({}): {} It is tried again later.",
            cost(usage),
            why.text(leader)
        ),
        Ended::Failed {
            why,
            is_taken: false,
            ..
        } => format!(
            "{leader} could not review this in the background: {} It is tried again later.",
            why.text(leader)
        ),
        Ended::Stopped {
            why: Stop::Handover,
            ..
        } => format!(
            "{leader}'s background review stopped: the conversation was opened, so it goes on there."
        ),
        Ended::Stopped {
            why: Stop::Shutdown,
            ..
        } => format!("{leader}'s background review stopped with Claude Manager."),
        Ended::Stopped {
            why: Stop::Ended, ..
        } => format!("{leader}'s background review stopped: the conversation was deleted."),
    }
}

/// `3m 05s, 48,210 input and 2,113 output tokens`
fn cost(usage: &Usage) -> String {
    let mut text = duration(usage.took);
    match (usage.input_tokens, usage.output_tokens) {
        (Some(input), Some(output)) => text.push_str(&format!(
            ", {} input and {} output tokens",
            grouped(input),
            grouped(output)
        )),
        (Some(input), None) => text.push_str(&format!(", {} input tokens", grouped(input))),
        (None, Some(output)) => text.push_str(&format!(", {} output tokens", grouped(output))),
        (None, None) => {}
    }
    text
}

fn duration(took: Duration) -> String {
    let seconds = took.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, seconds) => format!("{seconds}s"),
        (0, minutes, seconds) => format!("{minutes}m {seconds:02}s"),
        (hours, minutes, _) => format!("{hours}h {minutes:02}m"),
    }
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_timeline_says_what_a_review_cost() {
        let usage = Usage {
            took: Duration::from_secs(185),
            input_tokens: Some(48_210),
            output_tokens: Some(2_113),
        };
        assert_eq!(
            timeline("Main", &Ended::Reviewed(usage)),
            "Main's conversation reviewed this in the background: 3m 05s, 48,210 input and 2,113 output tokens."
        );
        assert_eq!(duration(Duration::from_secs(42)), "42s");
        assert_eq!(duration(Duration::from_secs(3_725)), "1h 02m");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn failures_wait_longer_each_time_and_a_lost_conversation_longest() {
        let other = Why::Exited {
            code: 1,
            reason: None,
        };
        assert_eq!(retry_after(&other, 1), Duration::from_secs(300));
        assert_eq!(retry_after(&other, 3), Duration::from_secs(1200));
        assert_eq!(retry_after(&other, 40), MAX_RETRY);
        assert_eq!(retry_after(&Why::NoConversation, 1), LOST_RETRY);
        assert_eq!(retry_after(&Why::UsageLimit(None), 9), ACCOUNT_RETRY);
    }
}
