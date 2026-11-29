//! One paired phone's connections: the established session (`current`) and at most one that
//! waits for the phone's hello (`pending`). A pending session does nothing until the phone
//! speaks inside it, since the relay can replay the request that opened it, and only then
//! replaces the current one.

mod live;

use std::time::Duration;

use cm_remote::api::{PartingReason, PhoneCapabilities, RateLimits};
use cm_remote::{Channel, DeviceId, Received, SessionId};
use tokio::time::Instant;

pub(crate) use live::{Live, Outcome};

use super::service::PhoneSession;

/// How long a new session may wait for the phone's hello.
pub(crate) const HELLO_TIMEOUT: Duration = Duration::from_secs(15);

struct Pending {
    channel: Channel,
    deadline: Instant,
    /// The phone speaks none of our versions: send the agreement, then drop it.
    is_closing: bool,
}

/// What a frame for a pending session led to.
pub(crate) enum Hello {
    /// Nothing to do yet.
    Waiting,
    /// The versions are agreed on `version`; the caller decides whether it may replace the
    /// current session, and calls [`Peer::promote`].
    Agreed { version: u16 },
    /// The session failed or speaks nothing we do.
    Dropped(&'static str),
}

pub(crate) struct Peer {
    pub(crate) device: DeviceId,
    pub(crate) current: Option<Live>,
    pending: Option<Pending>,
    /// The phone's rates, kept across its sessions.
    pub(crate) limits: RateLimits,
    /// When it last sent a request in a session that is still open.
    pub(crate) last_request: Option<Instant>,
}

impl Peer {
    pub(crate) fn new(device: DeviceId) -> Self {
        Self {
            device,
            current: None,
            pending: None,
            limits: RateLimits::new(),
            last_request: None,
        }
    }

    pub(crate) fn is_connected(&self) -> bool {
        self.current.is_some()
    }

    /// A new session awaits the phone's hello, in place of any earlier one that did.
    pub(crate) fn wait_for_hello(&mut self, channel: Channel, now: Instant) {
        self.pending = Some(Pending {
            channel,
            deadline: now + HELLO_TIMEOUT,
            is_closing: false,
        });
    }

    pub(crate) fn pending_session(&self) -> Option<SessionId> {
        self.pending
            .as_ref()
            .map(|pending| pending.channel.session_id())
    }

    pub(crate) fn current_session(&self) -> Option<SessionId> {
        self.current.as_ref().map(Live::session_id)
    }

    pub(crate) fn receive_pending(&mut self, frame: &[u8]) -> Hello {
        let Some(pending) = &mut self.pending else {
            return Hello::Waiting;
        };
        match pending.channel.receive(frame) {
            Ok(Some(Received::Established { version })) => Hello::Agreed { version },
            Ok(Some(Received::VersionMismatch { .. })) => {
                pending.is_closing = true;
                Hello::Waiting
            }
            Ok(_) => Hello::Waiting,
            Err(_) => {
                self.pending = None;
                Hello::Dropped("the hello did not open")
            }
        }
    }

    pub(crate) fn drop_pending(&mut self) {
        self.pending = None;
    }

    /// The pending session becomes the current one; the one it replaces ends.
    pub(crate) fn promote(
        &mut self,
        capabilities: PhoneCapabilities,
        session: Box<dyn PhoneSession>,
        now: Instant,
    ) -> Option<Live> {
        let pending = self.pending.take()?;
        let replaced = self
            .current
            .replace(Live::new(pending.channel, capabilities, session, now));
        self.last_request = None;
        replaced
    }

    pub(crate) fn receive_current(&mut self, frame: &[u8], now: Instant) -> Outcome {
        let Some(current) = &mut self.current else {
            return Outcome::default();
        };
        let outcome = current.receive(frame, &mut self.limits, now);
        if outcome.has_request {
            self.last_request = Some(now);
        }
        outcome
    }

    /// Ends the current session, if any; returns it so the caller can log and audit.
    pub(crate) fn end_current(&mut self) -> bool {
        self.last_request = None;
        match self.current.take() {
            Some(live) => {
                live.end();
                true
            }
            None => false,
        }
    }

    /// Drops both sessions; returns whether one was established.
    pub(crate) fn disconnect(&mut self) -> bool {
        self.pending = None;
        self.end_current()
    }

    pub(crate) fn part(&mut self, reason: PartingReason) {
        self.pending = None;
        if let Some(current) = &mut self.current {
            current.part(reason);
        }
    }

    /// The next payload of this phone's sessions: the pending one's first, then the current
    /// one's while its window has room. `Err` names the session that failed.
    pub(crate) fn poll_transmit(&mut self) -> Result<Option<(SessionId, Vec<u8>)>, Failed> {
        if let Some(pending) = &mut self.pending {
            let session = pending.channel.session_id();
            match pending.channel.poll_transmit() {
                Ok(Some(payload)) => return Ok(Some((session, payload))),
                Ok(None) if pending.is_closing => self.pending = None,
                Ok(None) => {}
                Err(_) => {
                    self.pending = None;
                    return Err(Failed::Pending);
                }
            }
        }
        let Some(current) = &mut self.current else {
            return Ok(None);
        };
        let session = current.session_id();
        match current.poll_transmit() {
            Ok(Some(payload)) => Ok(Some((session, payload))),
            Ok(None) => Ok(None),
            Err(why) => Err(Failed::Current(why)),
        }
    }

    /// Ends what timed out; returns why the current session ended, if it did.
    pub(crate) fn tick(&mut self, now: Instant) -> Option<&'static str> {
        if self
            .pending
            .as_ref()
            .is_some_and(|pending| pending.deadline <= now)
        {
            self.pending = None;
        }
        let current = self.current.as_mut()?;
        if current.has_parted() {
            return Some("parted");
        }
        current.tick(now)
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let pending = self.pending.as_ref().map(|pending| pending.deadline);
        let current = self.current.as_ref().and_then(Live::next_deadline);
        pending.into_iter().chain(current).min()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failed {
    Pending,
    Current(&'static str),
}
