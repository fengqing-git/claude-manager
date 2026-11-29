//! Making sure the person at the computer means it, at the moments that decide which phone may
//! come in and what it may do here: showing a QR code (whose sign-in code and offer let a phone
//! in), turning phone remote control on, and turning any of a phone's switches on (sending,
//! answering, full access). The daemon asks the operating system itself
//! (`cm_platform::presence`) and acts on its answer at once, so a program that can talk to the
//! daemon still can't answer for the person. Allowing the request a QR code took is covered by
//! the verification for that QR code; everything else (turning switches or phone remote control
//! off, removing a phone) asks nothing.
//!
//! [`Gate`] shows one dialog at a time, gives up after [`cm_proto::PRESENCE_TIMEOUT`] and pauses
//! after misses in a row; [`Presence`] is the system, or a stand-in in tests and the simulated
//! runtime. A computer with nothing to verify with says so, and the app's own confirmation then
//! stands alone, marked as such in the answer and the audit log.

pub(crate) mod check;
mod gate;
mod words;

use async_trait::async_trait;
use cm_platform::presence::{Outcome, PresenceError};
use tokio_util::sync::CancellationToken;

use crate::errors::Chain;

pub(crate) use gate::{Asking, Checked, Confirmed, Gate};
pub(crate) use words::{Purpose, reason};

/// One request's claim on the system's answer: the ticket the answer has to come back with,
/// and what closes the dialog when the request ends first, which dropping the binding does.
#[derive(Debug)]
pub(crate) struct Binding {
    ticket: u64,
    ended: CancellationToken,
}

impl Binding {
    pub(crate) fn new(ticket: u64) -> Self {
        Self {
            ticket,
            ended: CancellationToken::new(),
        }
    }

    pub(crate) fn ticket(&self) -> u64 {
        self.ticket
    }

    pub(crate) fn ended(&self) -> CancellationToken {
        self.ended.clone()
    }
}

impl Drop for Binding {
    fn drop(&mut self) {
        self.ended.cancel();
    }
}

/// What the subsystem hands out for a verification: its ticket, what the dialog says it is
/// for and the phone's name it quotes, and the end of what it is for.
#[derive(Clone)]
pub(crate) struct Ticket {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) ended: CancellationToken,
    pub(crate) purpose: Purpose,
}

/// What the system said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Verified,
    Cancelled,
    Failed,
    /// Nothing on this computer to verify with.
    Unavailable,
    /// No dialog could be shown, or the system failed: `reason` as `presence_failed` gives it.
    NotShown(&'static str),
}

#[async_trait]
pub(crate) trait Presence: Send + Sync {
    /// Asks the system to verify the person, showing `reason`. Dropping the future closes the
    /// dialog.
    async fn confirm(&self, reason: &str) -> Verdict;
}

/// The operating system's own dialog.
pub(crate) struct System;

#[async_trait]
impl Presence for System {
    async fn confirm(&self, reason: &str) -> Verdict {
        match cm_platform::presence::confirm_owner(reason).await {
            Ok(Outcome::Verified) => Verdict::Verified,
            Ok(Outcome::Cancelled) => Verdict::Cancelled,
            Ok(Outcome::Failed) => Verdict::Failed,
            Ok(Outcome::Unavailable) => Verdict::Unavailable,
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "the system could not verify the person");
                Verdict::NotShown(match error {
                    PresenceError::NotShown => "notShown",
                    PresenceError::Busy => "busy",
                    PresenceError::Reason | PresenceError::System(_) => "system",
                })
            }
        }
    }
}

/// The simulated runtime's: says yes at once, so development builds and their tests never show
/// a system dialog. Only reachable with `CM_RUNTIME=fake`, which the installed app ignores.
pub(crate) struct Simulated;

#[async_trait]
impl Presence for Simulated {
    async fn confirm(&self, _reason: &str) -> Verdict {
        tracing::info!("the simulated runtime verified the person without asking");
        Verdict::Verified
    }
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod gate_tests;
