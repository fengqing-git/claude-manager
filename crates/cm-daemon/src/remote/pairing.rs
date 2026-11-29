//! Adding a phone (docs/daemon-chat/remote.md, 〈配對流程〉): the QR code's offer, the one
//! request it takes and the reply it gets at once, and the person's answer. Pure state; the
//! subsystem sends what it says.
//!
//! The system verified the person before the QR code was made; only the connection that asked
//! for it may allow the request it takes. Every phone that asked with the offer's secret is
//! remembered, so that one that never paired can be removed from the member when the pairing
//! ends, and so is the offer for a while after the end, for a request already on its way.

use cm_proto::{
    PAIRING_OFFER_LIFETIME, PAIRING_REQUEST_TIMEOUT, PairingView, PhoneName, PhonePlatform,
};
use cm_remote::{DeviceId, PairingInvite, PendingPairing, PhoneHello, Platform, StaticKeypair};
use jiff::Timestamp;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::presence::{Binding, Confirmed};
use super::removals::Known;
use crate::connection::ConnectionId;

/// Bad requests one offer takes before it stops working.
pub(crate) const MAX_BAD_REQUESTS: u32 = 10;
/// How long an ended offer still tells a request made with it, so that the phone that sent it
/// is known to have signed in with the QR code.
pub(crate) const LATE_WINDOW: std::time::Duration = PAIRING_OFFER_LIFETIME;

/// How the QR code came to be: who asked for it, how the system verified the person, and the
/// member's devices just before its sign-in code was made.
pub(crate) struct Begun {
    pub(crate) by: ConnectionId,
    pub(crate) confirmed: Confirmed,
    pub(crate) known: Known,
}

/// An ended offer, kept for requests that were already on their way.
pub(crate) struct Late {
    invite: PairingInvite,
    known: Known,
    until: Instant,
}

impl Late {
    /// Whether `handshake` is a request made with this offer while it still counts; then
    /// whether its phone joined the member with the QR code.
    pub(crate) fn admits(
        &self,
        identity: &StaticKeypair,
        from: DeviceId,
        handshake: &[u8],
        now: Instant,
    ) -> Option<bool> {
        if now >= self.until {
            return None;
        }
        PendingPairing::receive(identity, self.invite.offer(), handshake).ok()?;
        Some(self.known.is_new(from))
    }
}

/// A phone's request the person has to answer.
pub(crate) struct Request {
    pub(crate) pending: PendingPairing,
    pub(crate) hello: PhoneHello,
    pub(crate) device: DeviceId,
    /// The wire version the phone paired with.
    pub(crate) wire_version: u8,
}

enum Stage {
    Waiting {
        invite: PairingInvite,
        deadline: Instant,
        bad_requests: u32,
    },
    Requested {
        invite: PairingInvite,
        request: Box<Request>,
        deadline: Instant,
        bad_requests: u32,
        /// The system is verifying the person for this request; whatever ends the request
        /// drops it, which closes the dialog.
        confirming: Option<Binding>,
    },
    /// Over; the view says how, until the next begin or a cancel.
    Ended,
}

pub(crate) struct Pairing {
    stage: Stage,
    view: PairingView,
    begun_by: ConnectionId,
    confirmed: Confirmed,
    known: Known,
    /// Phones that asked with the offer's secret and have not been settled yet.
    asked: Vec<DeviceId>,
    late: Option<Late>,
}

/// What a pairing request led to; the subsystem answers the phones it names.
pub(crate) enum Received {
    /// No offer is showing: refuse with `Expired`.
    NoOffer,
    /// Not made with the offer's secret: refuse with `Invalid`. `voided` names a requesting
    /// phone to refuse with `Expired` when this was one bad request too many.
    Invalid {
        is_voided: bool,
        voided: Option<DeviceId>,
    },
    /// The person now has to answer; `reply` goes to the phone at once.
    Requested { reply: Vec<u8> },
    /// A second phone used the same secret: refuse both with `Expired`.
    Conflict { first: DeviceId },
}

impl Pairing {
    /// Shows `invite` until the earlier of the server's `code_expires_at` and two minutes.
    pub(crate) fn begin(
        invite: PairingInvite,
        code_expires_at: Timestamp,
        begun: Begun,
        now: Instant,
    ) -> Self {
        let left = code_expires_at
            .duration_since(Timestamp::now())
            .try_into()
            .unwrap_or_default();
        let lifetime = PAIRING_OFFER_LIFETIME.min(left);
        Self {
            stage: Stage::Waiting {
                invite,
                deadline: now + lifetime,
                bad_requests: 0,
            },
            view: PairingView::Waiting {
                expires_at: wall_clock(lifetime),
            },
            begun_by: begun.by,
            confirmed: begun.confirmed,
            known: begun.known,
            asked: Vec::new(),
            late: None,
        }
    }

    /// The connection that asked for the QR code: the only one that may allow its request.
    pub(crate) fn begun_by(&self) -> ConnectionId {
        self.begun_by
    }

    /// How the system verified the person before the QR code was made.
    pub(crate) fn confirmed(&self) -> Confirmed {
        self.confirmed
    }

    /// Whether `device` joined the member after the QR code's sign-in code was made.
    pub(crate) fn is_new(&self, device: DeviceId) -> bool {
        self.known.is_new(device)
    }

    /// The phones that asked with the offer's secret and joined the member with the QR code,
    /// once the pairing has ended; each only once.
    pub(crate) fn take_unpaired(&mut self) -> Vec<DeviceId> {
        if self.is_open() {
            return Vec::new();
        }
        let known = &self.known;
        std::mem::take(&mut self.asked)
            .into_iter()
            .filter(|device| known.is_new(*device))
            .collect()
    }

    /// The ended offer, for requests still on their way.
    pub(crate) fn late(&self) -> Option<&Late> {
        self.late.as_ref()
    }

    pub(crate) fn into_late(self) -> Option<Late> {
        self.late
    }

    pub(crate) fn view(&self) -> &PairingView {
        &self.view
    }

    pub(crate) fn qr(&self) -> Option<cm_proto::PairingQrText> {
        match &self.stage {
            Stage::Waiting { invite, .. } => {
                Some(cm_proto::PairingQrText::new(invite.encode().as_str()))
            }
            _ => None,
        }
    }

    pub(crate) fn expires_at(&self) -> Option<Timestamp> {
        match &self.view {
            PairingView::Waiting { expires_at } => Some(*expires_at),
            _ => None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        !matches!(self.stage, Stage::Ended)
    }

    pub(crate) fn receive(
        &mut self,
        identity: &StaticKeypair,
        from: DeviceId,
        handshake: &[u8],
        wire_version: u8,
        now: Instant,
    ) -> Received {
        let received = match &self.stage {
            Stage::Waiting { invite, .. } | Stage::Requested { invite, .. } => {
                PendingPairing::receive(identity, invite.offer(), handshake)
            }
            Stage::Ended => return Received::NoOffer,
        };
        let Ok((pending, hello, reply)) = received else {
            let bad = match &mut self.stage {
                Stage::Waiting { bad_requests, .. } | Stage::Requested { bad_requests, .. } => {
                    *bad_requests += 1;
                    *bad_requests
                }
                Stage::Ended => MAX_BAD_REQUESTS,
            };
            if bad < MAX_BAD_REQUESTS {
                return Received::Invalid {
                    is_voided: false,
                    voided: None,
                };
            }
            let voided = self.requester();
            self.end(PairingView::Expired);
            return Received::Invalid {
                is_voided: true,
                voided,
            };
        };
        if !self.asked.contains(&from) {
            self.asked.push(from);
        }
        if let Some(first) = self.requester() {
            self.end(PairingView::Conflict);
            return Received::Conflict { first };
        }
        let Stage::Waiting {
            invite,
            bad_requests,
            ..
        } = std::mem::replace(&mut self.stage, Stage::Ended)
        else {
            return Received::NoOffer;
        };
        let code = pending.confirmation_code().value();
        self.view = PairingView::Requested {
            name: PhoneName::new(hello.device_name.clone()),
            platform: platform(hello.platform),
            app_version: hello.app_version.clone(),
            check: format!("{code:06}"),
            expires_at: wall_clock(PAIRING_REQUEST_TIMEOUT),
        };
        self.stage = Stage::Requested {
            invite,
            request: Box::new(Request {
                pending,
                hello,
                device: from,
                wire_version,
            }),
            deadline: now + PAIRING_REQUEST_TIMEOUT,
            bad_requests,
            confirming: None,
        };
        Received::Requested { reply }
    }

    /// The request to refuse; the pairing stays requested until [`Pairing::finish`].
    pub(crate) fn take_request(&mut self) -> Option<Request> {
        if !matches!(self.stage, Stage::Requested { .. }) {
            return None;
        }
        match std::mem::replace(&mut self.stage, Stage::Ended) {
            Stage::Requested {
                request, invite, ..
            } => {
                self.keep_late(invite);
                Some(*request)
            }
            other => {
                self.stage = other;
                None
            }
        }
    }

    /// Binds the system's verification under `ticket` to the request waiting now, replacing
    /// an earlier one; returns the binding's end and the name the phone gave.
    pub(crate) fn confirm(&mut self, ticket: u64) -> Option<(CancellationToken, String)> {
        let Stage::Requested {
            request,
            confirming,
            ..
        } = &mut self.stage
        else {
            return None;
        };
        let binding = Binding::new(ticket);
        let ended = binding.ended();
        *confirming = Some(binding);
        Some((ended, request.hello.device_name.clone()))
    }

    /// The request to allow, if it is the one verified under `ticket`; the pairing stays
    /// requested until [`Pairing::finish`].
    pub(crate) fn take_confirmed(&mut self, ticket: u64) -> Option<Request> {
        let Stage::Requested { confirming, .. } = &self.stage else {
            return None;
        };
        if confirming.as_ref().map(Binding::ticket) != Some(ticket) {
            return None;
        }
        self.take_request()
    }

    pub(crate) fn finish(&mut self, view: PairingView) {
        self.end(view);
    }

    /// Ends what timed out; returns a requesting phone to refuse with `Expired`, and whether
    /// anything changed.
    pub(crate) fn tick(&mut self, now: Instant) -> (bool, Option<DeviceId>) {
        let is_due = match &self.stage {
            Stage::Waiting { deadline, .. } | Stage::Requested { deadline, .. } => *deadline <= now,
            Stage::Ended => false,
        };
        if !is_due {
            return (false, None);
        }
        let requester = self.requester();
        self.end(PairingView::Expired);
        (true, requester)
    }

    /// Whether `payload` from `from` is the asking phone giving its request up: then the pairing
    /// ends, `withdrawn`. Only the phone that made the request can make one that counts.
    pub(crate) fn withdraw(&mut self, from: DeviceId, payload: &[u8]) -> bool {
        let Stage::Requested { request, .. } = &self.stage else {
            return false;
        };
        if request.device != from || !request.pending.is_withdrawn_by(payload) {
            return false;
        }
        self.end(PairingView::Withdrawn);
        true
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        match &self.stage {
            Stage::Waiting { deadline, .. } | Stage::Requested { deadline, .. } => Some(*deadline),
            Stage::Ended => None,
        }
    }

    /// The phone waiting for an answer, if one is.
    pub(crate) fn requester(&self) -> Option<DeviceId> {
        match &self.stage {
            Stage::Requested { request, .. } => Some(request.device),
            _ => None,
        }
    }

    pub(crate) fn is_waiting(&self) -> bool {
        matches!(self.stage, Stage::Waiting { .. })
    }

    fn end(&mut self, view: PairingView) {
        match std::mem::replace(&mut self.stage, Stage::Ended) {
            Stage::Waiting { invite, .. } | Stage::Requested { invite, .. } => {
                self.keep_late(invite);
            }
            Stage::Ended => {}
        }
        self.view = view;
    }

    fn keep_late(&mut self, invite: PairingInvite) {
        self.late = Some(Late {
            invite,
            known: self.known.clone(),
            until: Instant::now() + LATE_WINDOW,
        });
    }
}

pub(crate) fn platform(platform: Platform) -> PhonePlatform {
    match platform {
        Platform::Ios => PhonePlatform::Ios,
        Platform::Android => PhonePlatform::Android,
        Platform::Other(_) => PhonePlatform::Other,
    }
}

fn wall_clock(after: std::time::Duration) -> Timestamp {
    let after = jiff::SignedDuration::try_from(after).unwrap_or_default();
    Timestamp::now()
        .checked_add(after)
        .unwrap_or_else(|_| Timestamp::now())
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
