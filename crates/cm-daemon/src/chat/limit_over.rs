//! The end of a used-up limit of an account's second sign-in (`docs/engines.md`). The account's
//! readings are the first one's and never tell of it: the conversation that keeps messages for
//! it does.

use cm_proto::chat::{ChatListEntry, Timestamp};
use jiff::SignedDuration;
use tokio::time::Instant;

use super::handle::{KeptMessages, RunnerStatus};
use super::list::entry;
use super::service::{ChatService, Live};

/// It is told this much after the limit's end, as the end of the account's own limits is.
const AFTER_RESET: SignedDuration = SignedDuration::from_secs(1);

/// What a conversation kept may go now, once the person sends it.
#[derive(Debug, Clone)]
pub(crate) struct LimitOver {
    pub(crate) entry: ChatListEntry,
    /// Claude Code's name for the limit's window.
    pub(crate) window: String,
    pub(crate) waiting: u32,
}

impl LimitOver {
    /// None once nothing is kept, and for a fork not named yet, which nothing opens.
    pub(super) fn of(service: &ChatService, live: &Live, status: &RunnerStatus) -> Option<Self> {
        if live.is_stand_in(&status.chat) {
            return None;
        }
        let kept = status.kept.as_ref().filter(|kept| kept.count > 0)?;
        Some(Self {
            entry: entry(service, live, status),
            window: kept.window.clone()?,
            waiting: kept.count,
        })
    }
}

/// The end of the limit one conversation keeps messages for, while it is still ahead.
#[derive(Debug, Default)]
pub(super) struct LimitClock {
    until: Option<Timestamp>,
}

impl LimitClock {
    /// Follows what the conversation keeps `now`, and says when to look whether the limit is
    /// over. An end moved to the past is none: `claude` started again with another sign-in, or a
    /// turn went through before it.
    pub(super) fn follow(
        &mut self,
        kept: Option<&KeptMessages>,
        now: Timestamp,
    ) -> Option<Instant> {
        self.until = kept
            .and_then(|kept| kept.resets_at)
            .filter(|at| *at > now || self.until == Some(*at));
        let wait = now.duration_until(self.until?) + AFTER_RESET;
        // Later than the clock can say is never.
        Instant::now().checked_add(wait.max(SignedDuration::ZERO).unsigned_abs())
    }

    /// Whether the limit is over, said once.
    pub(super) fn take_over(&mut self, now: Timestamp) -> bool {
        self.until.take_if(|until| *until <= now).is_some()
    }
}

#[cfg(test)]
#[path = "limit_over_tests.rs"]
mod tests;
