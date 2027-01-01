//! How often a conversation is rebuilt after its runner or one of its programs ended under it
//! (stage2.md, 執行者當掉後的重建): each rebuild in a row waits longer, and past
//! [`RecoveryPolicy::max_rebuilds`] within [`RecoveryPolicy::window`] the conversation stops,
//! ended, until the person continues it.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_proto::{ChatHostRecovery, ChatRecoveryCause, ChatRecoveryState};
use tokio::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecoveryPolicy {
    /// The wait before the first rebuild in a row; each one after waits [`GROWTH`] times longer.
    pub(crate) first_delay: Duration,
    pub(crate) max_delay: Duration,
    pub(crate) max_rebuilds: usize,
    /// Breaks longer ago than this no longer count.
    pub(crate) window: Duration,
    /// How long the programs that are left get to end before a rebuild goes on without them.
    pub(crate) settle: Duration,
}

const GROWTH: u32 = 5;

impl Default for RecoveryPolicy {
    fn default() -> Self {
        Self {
            first_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
            max_rebuilds: 3,
            window: Duration::from_secs(10 * 60),
            settle: Duration::from_secs(10),
        }
    }
}

/// What ended under a conversation, as its logs and the host's view say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Breakage {
    /// The runner's task panicked.
    RunnerPanicked,
    /// The runner's task ended though nobody let it go.
    RunnerStopped,
    BridgeEnded,
    ClaudeEnded,
    /// A rebuild's bridge or `claude` could not be started.
    StartFailed,
}

impl Breakage {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Self::RunnerPanicked => "runner_panicked",
            Self::RunnerStopped => "runner_stopped",
            Self::BridgeEnded => "bridge_ended",
            Self::ClaudeEnded => "claude_ended",
            Self::StartFailed => "start_failed",
        }
    }

    fn cause(self) -> ChatRecoveryCause {
        match self {
            Self::RunnerPanicked | Self::RunnerStopped => ChatRecoveryCause::RunnerFailed,
            Self::BridgeEnded => ChatRecoveryCause::BridgeEnded,
            Self::ClaudeEnded => ChatRecoveryCause::ClaudeEnded,
            Self::StartFailed => ChatRecoveryCause::StartFailed,
        }
    }
}

/// One rebuild allowed: which in a row, and how long it waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Attempt {
    pub(crate) number: u32,
    pub(crate) delay: Duration,
}

/// The breaks of one conversation, shared by its supervisor and its runners.
#[derive(Debug)]
pub(crate) struct Recovery {
    policy: RecoveryPolicy,
    breaks: Mutex<VecDeque<Instant>>,
}

impl Recovery {
    pub(crate) fn new(policy: RecoveryPolicy) -> Self {
        Self {
            policy,
            breaks: Mutex::default(),
        }
    }

    pub(crate) fn policy(&self) -> RecoveryPolicy {
        self.policy
    }

    /// Without any rebuild allowed, what ends under a conversation ends it, as before rebuilds.
    pub(crate) fn is_off(&self) -> bool {
        self.policy.max_rebuilds == 0
    }

    fn breaks(&self, now: Instant) -> std::sync::MutexGuard<'_, VecDeque<Instant>> {
        let mut breaks = self.breaks.lock().unwrap_or_else(PoisonError::into_inner);
        while breaks
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= self.policy.window)
        {
            breaks.pop_front();
        }
        breaks
    }

    /// Whether one more break would still be rebuilt.
    pub(crate) fn has_room(&self, now: Instant) -> bool {
        self.breaks(now).len() < self.policy.max_rebuilds
    }

    /// Counts a break: the rebuild it gets, or none once there were too many.
    pub(crate) fn claim(&self, now: Instant) -> Option<Attempt> {
        let mut breaks = self.breaks(now);
        if breaks.len() >= self.policy.max_rebuilds {
            return None;
        }
        breaks.push_back(now);
        let number = u32::try_from(breaks.len()).unwrap_or(u32::MAX);
        let growth = GROWTH.saturating_pow(number - 1);
        let delay = self
            .policy
            .first_delay
            .saturating_mul(growth)
            .min(self.policy.max_delay);
        Some(Attempt { number, delay })
    }

    /// Rebuilds in a row within the window, for a conversation that stops.
    pub(crate) fn count(&self, now: Instant) -> u32 {
        u32::try_from(self.breaks(now).len()).unwrap_or(u32::MAX)
    }
}

/// The host's view of a rebuild under way.
pub(crate) fn rebuilding(cause: Breakage, attempt: u32) -> ChatHostRecovery {
    shown(ChatRecoveryState::Rebuilding, cause, attempt)
}

/// The host's view of a conversation that broke too often.
pub(crate) fn stopped(cause: Breakage, attempt: u32) -> ChatHostRecovery {
    shown(ChatRecoveryState::Stopped, cause, attempt)
}

/// The host's view of a conversation whose messages wait until one of the others is through:
/// nothing broke.
pub(crate) fn waiting_for_place() -> ChatHostRecovery {
    ChatHostRecovery {
        state: ChatRecoveryState::WaitingForPlace,
        cause: ChatRecoveryCause::Unknown,
        attempt: 0,
        at: jiff::Timestamp::now(),
    }
}

fn shown(state: ChatRecoveryState, cause: Breakage, attempt: u32) -> ChatHostRecovery {
    ChatHostRecovery {
        state,
        cause: cause.cause(),
        attempt,
        at: jiff::Timestamp::now(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn waits_longer_each_time_and_stops_past_the_limit() {
        let recovery = Recovery::new(RecoveryPolicy::default());
        let start = Instant::now();
        let delays: Vec<Duration> = (0..3)
            .map(|_| recovery.claim(start).unwrap().delay)
            .collect();
        assert_eq!(
            delays,
            [1, 5, 25].map(Duration::from_secs),
            "longer each time in a row"
        );
        assert!(!recovery.has_room(start));
        assert_eq!(
            recovery.claim(start),
            None,
            "a fourth break in a row stops it"
        );
        assert_eq!(recovery.count(start), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn breaks_long_ago_no_longer_count() {
        let policy = RecoveryPolicy::default();
        let recovery = Recovery::new(policy);
        let start = Instant::now();
        for _ in 0..3 {
            recovery.claim(start).unwrap();
        }
        let later = start + policy.window;
        assert!(recovery.has_room(later));
        assert_eq!(
            recovery.claim(later),
            Some(Attempt {
                number: 1,
                delay: policy.first_delay
            })
        );
    }

    #[test]
    fn never_waits_past_the_longest_delay() {
        let policy = RecoveryPolicy {
            max_rebuilds: 10,
            ..RecoveryPolicy::default()
        };
        let recovery = Recovery::new(policy);
        let now = Instant::now();
        let last = (0..10).filter_map(|_| recovery.claim(now)).last().unwrap();
        assert_eq!(last.delay, policy.max_delay);
    }
}
