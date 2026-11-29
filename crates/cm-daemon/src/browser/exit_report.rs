//! Logs an account browser that ended without the daemon closing it. Product cores keep no
//! crash dumps, so the main process's exit status in the daemon log is what support gets.

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;

/// Why the monitor stopped watching a running browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ended {
    /// The daemon closed it: the account stopped, the window was closed from the app, or
    /// the daemon is quitting. The closing side logs why.
    Asked,
    /// A part of the session (its network endpoint, process channel, local services or
    /// memory watch) stopped and took the browser down with it; [`StopWhy`] says which.
    Stopped,
    ControlClosed,
    ProxyLost,
    Exited,
}

impl Ended {
    fn name(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Stopped => "stopped",
            Self::ControlClosed => "control_closed",
            Self::ProxyLost => "proxy_lost",
            Self::Exited => "exited",
        }
    }
}

/// What made a part of the session stop the whole browser; the first part to stop says so.
#[derive(Clone, Default)]
pub(super) struct StopWhy(Arc<Mutex<Option<String>>>);

impl StopWhy {
    pub(super) fn record(&self, why: impl Into<String>) {
        let mut slot = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(why.into());
        }
    }

    pub(super) fn read(&self) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// How the main process ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Status {
    Code(i32),
    #[cfg_attr(windows, allow(dead_code))]
    Signal(i32),
}

impl fmt::Display for Status {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            // Windows reports crashes as NTSTATUS values, which read best in hex.
            Self::Code(code) if code < 0 => {
                write!(formatter, "exit code {:#010X}", code.cast_unsigned())
            }
            Self::Code(code) => write!(formatter, "exit code {code}"),
            Self::Signal(signal) => write!(formatter, "signal {signal}"),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Quiet,
    Stopped,
    Exited,
    Unexpected(Status),
    StillRunning,
}

/// A browser that ends by itself also closes its process channel and network endpoint, which
/// stop the session; with an exit status it is reported as the browser ending, not a stop.
fn outcome(cause: Ended, status: Option<Status>) -> Outcome {
    match (cause, status) {
        (Ended::Asked, _) => Outcome::Quiet,
        (_, Some(Status::Code(0))) => Outcome::Exited,
        (_, Some(status)) => Outcome::Unexpected(status),
        (Ended::Stopped, None) => Outcome::Stopped,
        (_, None) => Outcome::StillRunning,
    }
}

/// Waits briefly for the exit status: the control pipe closes a moment before a crashed
/// process can be reaped.
pub(super) async fn settle(cause: Ended, poll: impl Fn() -> Option<Status>) -> Option<Status> {
    if cause == Ended::Asked {
        return None;
    }
    for _ in 0..20 {
        if let Some(status) = poll() {
            return Some(status);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    None
}

pub(super) fn log(account: InstanceId, cause: Ended, status: Option<Status>, why: &StopWhy) {
    let cause_name = cause.name();
    match outcome(cause, status) {
        Outcome::Quiet => {}
        Outcome::Stopped => tracing::warn!(
            %account,
            why = why.read().as_deref().unwrap_or("unrecorded"),
            "Claude Manager closed the account browser"
        ),
        Outcome::Exited => tracing::info!(%account, cause = cause_name, "account browser exited"),
        Outcome::Unexpected(status) => tracing::warn!(
            %account,
            cause = cause_name,
            %status,
            "account browser ended unexpectedly"
        ),
        Outcome::StillRunning => tracing::warn!(
            %account,
            cause = cause_name,
            "account browser session ended while the browser still ran; closing it"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_browsers_the_daemon_did_not_close_are_reported() {
        assert_eq!(
            outcome(Ended::Asked, Some(Status::Signal(6))),
            Outcome::Quiet
        );
        assert_eq!(outcome(Ended::Asked, None), Outcome::Quiet);
        assert_eq!(
            outcome(Ended::ControlClosed, Some(Status::Code(0))),
            Outcome::Exited
        );
        assert_eq!(
            outcome(Ended::ControlClosed, Some(Status::Signal(6))),
            Outcome::Unexpected(Status::Signal(6))
        );
        assert_eq!(
            outcome(Ended::Exited, Some(Status::Code(-2_147_483_645))),
            Outcome::Unexpected(Status::Code(-2_147_483_645))
        );
        assert_eq!(outcome(Ended::ProxyLost, None), Outcome::StillRunning);
        // Stopped by a part of the session while the browser still ran.
        assert_eq!(outcome(Ended::Stopped, None), Outcome::Stopped);
        // The browser ended first and its channels stopped the session: its exit is reported.
        assert_eq!(
            outcome(Ended::Stopped, Some(Status::Code(0))),
            Outcome::Exited
        );
        assert_eq!(
            outcome(Ended::Stopped, Some(Status::Signal(6))),
            Outcome::Unexpected(Status::Signal(6))
        );
    }

    #[test]
    fn the_first_part_to_stop_names_the_reason() {
        let why = StopWhy::default();
        assert_eq!(why.read(), None);
        why.clone().record("network endpoint failed: reset");
        why.record("process channel ended");
        assert_eq!(
            why.read().as_deref(),
            Some("network endpoint failed: reset")
        );
    }

    #[test]
    fn statuses_read_as_support_looks_them_up() {
        assert_eq!(Status::Signal(6).to_string(), "signal 6");
        assert_eq!(Status::Code(1).to_string(), "exit code 1");
        assert_eq!(
            Status::Code(-2_147_483_645).to_string(),
            "exit code 0x80000003"
        );
        assert_eq!(
            Status::Code(-1_073_741_819).to_string(),
            "exit code 0xC0000005"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn settling_waits_a_moment_for_the_status_but_not_after_a_close() {
        let calls = std::cell::Cell::new(0);
        let status = settle(Ended::ControlClosed, || {
            calls.set(calls.get() + 1);
            (calls.get() == 3).then_some(Status::Signal(6))
        })
        .await;
        assert_eq!(status, Some(Status::Signal(6)));
        assert_eq!(calls.get(), 3);
        assert_eq!(settle(Ended::ControlClosed, || None).await, None);
        assert_eq!(settle(Ended::Asked, || Some(Status::Code(0))).await, None);
        assert_eq!(
            settle(Ended::Stopped, || Some(Status::Signal(6))).await,
            Some(Status::Signal(6))
        );
    }
}
