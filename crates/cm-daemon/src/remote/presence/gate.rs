//! One system dialog at a time, a time limit on it, and a pause after misses in a row, so a
//! program can't keep putting the dialog in front of the person until they give in.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_proto::{ApiError, ErrorCode, PRESENCE_TIMEOUT};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Presence, Verdict};
use crate::remote::audit::Entry;

/// Misses in a row (cancelled, failed, timed out) after which the next dialog waits.
const FREE_MISSES: u32 = 3;
const FIRST_PAUSE: Duration = Duration::from_secs(30);
/// The pause doubles with each further miss, up to this.
const LONGEST_PAUSE: Duration = Duration::from_secs(5 * 60);

/// How the person was confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Confirmed {
    BySystem,
    /// The computer has nothing to verify with, so the app's own confirmation stands alone.
    InAppOnly,
}

impl Confirmed {
    pub(crate) fn is_unverified(self) -> bool {
        self == Self::InAppOnly
    }

    /// What the audit log records next to the change.
    pub(crate) fn entry(self) -> Entry {
        match self {
            Self::BySystem => Entry::PresenceVerified,
            Self::InAppOnly => Entry::PresenceUnavailable,
        }
    }
}

/// Why nothing changes, and what the audit log records about it.
#[derive(Debug)]
pub(crate) struct Refusal {
    pub(crate) error: ApiError,
    pub(crate) entry: Option<Entry>,
}

#[derive(Debug)]
pub(crate) enum Checked {
    Confirmed(Confirmed),
    Refused(Refusal),
    /// What it was for ended while the dialog showed, which closed it.
    Ended,
}

pub(crate) struct Gate {
    presence: Arc<dyn Presence>,
    asking: tokio::sync::Mutex<()>,
    misses: Mutex<Misses>,
    timeout: Duration,
}

/// The right to show the dialog, held from before the request is bound until it is answered.
pub(crate) struct Asking<'a> {
    gate: &'a Gate,
    _held: tokio::sync::MutexGuard<'a, ()>,
}

impl Gate {
    pub(crate) fn new(presence: Arc<dyn Presence>) -> Self {
        Self {
            presence,
            asking: tokio::sync::Mutex::new(()),
            misses: Mutex::new(Misses::default()),
            timeout: PRESENCE_TIMEOUT,
        }
    }

    /// `busy` while another dialog shows: one is never queued behind another.
    pub(crate) fn begin(&self) -> Result<Asking<'_>, Refusal> {
        let held = self.asking.try_lock().map_err(|_| Refusal {
            error: ApiError::new(
                ErrorCode::Busy,
                "the system is verifying the person already",
            )
            .with_param("reason", "presence"),
            entry: None,
        })?;
        Ok(Asking {
            gate: self,
            _held: held,
        })
    }

    fn misses(&self) -> MutexGuard<'_, Misses> {
        self.misses.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Asking<'_> {
    /// Asks the system with `reason`, until it answers, the time is up, or `ended` fires.
    pub(crate) async fn confirm(&self, reason: &str, ended: &CancellationToken) -> Checked {
        let gate = self.gate;
        if let Some(wait) = gate.misses().pause(Instant::now()) {
            return Checked::Refused(throttled(wait));
        }
        let answer = tokio::select! {
            () = ended.cancelled() => return Checked::Ended,
            answer = tokio::time::timeout(gate.timeout, gate.presence.confirm(reason)) => answer,
        };
        let verdict = answer.ok();
        gate.misses().record(verdict, Instant::now());
        match verdict {
            Some(Verdict::Verified) => Checked::Confirmed(Confirmed::BySystem),
            Some(Verdict::Unavailable) => Checked::Confirmed(Confirmed::InAppOnly),
            Some(Verdict::Cancelled) => refused(
                ApiError::new(
                    ErrorCode::PresenceCancelled,
                    "the person closed the system's verification",
                ),
                Entry::PresenceCancelled,
            ),
            Some(Verdict::Failed) => refused(
                ApiError::new(
                    ErrorCode::PresenceFailed,
                    "the system did not verify the person",
                )
                .with_param("reason", "failed"),
                Entry::PresenceFailed,
            ),
            Some(Verdict::NotShown(reason)) => refused(
                ApiError::new(
                    ErrorCode::PresenceFailed,
                    "the system could not show its verification",
                )
                .with_param("reason", reason),
                Entry::PresenceFailed,
            ),
            None => refused(
                ApiError::new(
                    ErrorCode::PresenceTimedOut,
                    "nobody answered the system's verification in time",
                )
                .with_param("seconds", gate.timeout.as_secs()),
                Entry::PresenceTimedOut,
            ),
        }
    }
}

fn refused(error: ApiError, entry: Entry) -> Checked {
    Checked::Refused(Refusal {
        error,
        entry: Some(entry),
    })
}

fn throttled(wait: Duration) -> Refusal {
    let seconds = wait.as_secs() + u64::from(wait.subsec_nanos() > 0);
    Refusal {
        error: ApiError::new(
            ErrorCode::RateLimited,
            "too many system verifications missed in a row",
        )
        .with_param("retryAfter", seconds)
        .with_param("reason", "presence"),
        entry: Some(Entry::PresenceThrottled),
    }
}

/// Misses in a row, and until when the next dialog waits.
#[derive(Debug, Default)]
struct Misses {
    count: u32,
    until: Option<Instant>,
}

impl Misses {
    fn pause(&self, now: Instant) -> Option<Duration> {
        self.until
            .filter(|until| *until > now)
            .map(|until| until - now)
    }

    /// `None` is a dialog nobody answered in time.
    fn record(&mut self, verdict: Option<Verdict>, now: Instant) {
        match verdict {
            Some(Verdict::Verified) => *self = Self::default(),
            Some(Verdict::Unavailable | Verdict::NotShown(_)) => {}
            Some(Verdict::Cancelled | Verdict::Failed) | None => {
                self.count += 1;
                if let Some(beyond) = self.count.checked_sub(FREE_MISSES) {
                    let pause = FIRST_PAUSE
                        .saturating_mul(1 << beyond.min(8))
                        .min(LONGEST_PAUSE);
                    self.until = Some(now + pause);
                }
            }
        }
    }
}
