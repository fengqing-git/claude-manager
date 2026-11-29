//! What arrives from a phone through the relay: pairing requests, session requests and the
//! frames of sessions, and the relay's word that a frame was not delivered.

use cm_proto::RemoteOutcome;
use cm_remote::api::protocol_versions;
use cm_remote::{
    Channel, DeviceId, PairingRefusalReason, SessionId, SessionRefusalReason, VersionRange,
    WireMessage, accept_session, refuse_unsupported,
};
use tokio::time::Instant;

use super::transmit::Queued;
use super::{Actor, Secrets};
use crate::remote::audit::Entry;
use crate::remote::pairing::Received;
use crate::remote::peer::{Hello, Peer};
use crate::remote::relay::frame::Undeliverable;
use crate::remote::secrets::PhoneId;
use crate::remote::service::{SessionContext, Wake};
use crate::remote::short;

use super::link::short_phone;

impl Actor {
    pub(super) async fn on_payload(&mut self, from: DeviceId, payload: &[u8]) {
        let wire_version = payload.first().copied().unwrap_or_default();
        match WireMessage::parse(payload) {
            Ok(WireMessage::PairingRequest(handshake)) => {
                self.on_pairing_request(from, handshake, wire_version).await;
            }
            Ok(WireMessage::SessionRequest { session, handshake }) => {
                self.on_session_request(from, session, handshake, wire_version);
            }
            Ok(WireMessage::SessionFrame { session, frame }) => {
                self.on_session_frame(from, session, frame).await;
            }
            // Answers and refusals are the computer's to send, not to receive.
            Ok(_) => {}
            // A withdrawal is a tag the wire parser leaves unknown: only the request it names can
            // read it.
            Err(_) if self.on_withdrawal(from, payload) => {}
            Err(_) => {
                if let Some(refusal) = refuse_unsupported(payload) {
                    self.queue_to(from, refusal);
                }
            }
        }
    }

    /// The asking phone gave its request up: the prompt comes down at once.
    fn on_withdrawal(&mut self, from: DeviceId, payload: &[u8]) -> bool {
        let Some(pairing) = &mut self.pairing else {
            return false;
        };
        if !pairing.withdraw(from, payload) {
            return false;
        }
        tracing::info!(device = %short(from), "a phone gave up asking to pair");
        self.audit(Entry::PairingWithdrawn, None, RemoteOutcome::Succeeded);
        self.reconcile_link();
        true
    }

    async fn on_pairing_request(&mut self, from: DeviceId, handshake: &[u8], wire_version: u8) {
        let now = Instant::now();
        if !self.limits.admit(from, false, now) {
            return;
        }
        let received = match (&self.secrets, &mut self.pairing) {
            (Secrets::Read(Some(pairings)), Some(pairing)) => {
                pairing.receive(&pairings.identity, from, handshake, wire_version, now)
            }
            _ => Received::NoOffer,
        };
        match received {
            Received::NoOffer => {
                let late = match &self.secrets {
                    Secrets::Read(Some(pairings)) => {
                        self.late_request(&pairings.identity, from, handshake, now)
                    }
                    _ => None,
                };
                if late == Some(true) {
                    tracing::info!(device = %short(from), "a phone asked with a QR code that had just ended");
                    self.unpaired(from).await;
                }
                self.refuse_pairing(from, PairingRefusalReason::Expired);
            }
            Received::Invalid { is_voided, voided } => {
                self.refuse_pairing(from, PairingRefusalReason::Invalid);
                if let Some(requester) = voided {
                    self.refuse_pairing(requester, PairingRefusalReason::Expired);
                }
                if is_voided {
                    tracing::info!("a pairing offer took too many bad requests");
                    self.delete_sign_in_code();
                    self.audit(Entry::PairingExpired, None, RemoteOutcome::Refused);
                    self.reconcile_link();
                }
            }
            Received::Requested { reply } => {
                tracing::info!(device = %short(from), "a phone asked to pair");
                // At once: both screens show the digits of the whole handshake.
                self.queue_to(from, WireMessage::PairingReply(&reply).encode());
                self.delete_sign_in_code();
                self.audit(Entry::PairingRequested, None, RemoteOutcome::Succeeded);
            }
            Received::Conflict { first } => {
                tracing::info!("two phones used the same pairing code");
                self.refuse_pairing(from, PairingRefusalReason::Expired);
                self.refuse_pairing(first, PairingRefusalReason::Expired);
                self.audit(Entry::PairingConflict, None, RemoteOutcome::Refused);
                self.reconcile_link();
            }
        }
    }

    pub(super) fn refuse_pairing(&mut self, to: DeviceId, reason: PairingRefusalReason) {
        let refusal = WireMessage::PairingRefusal {
            reason,
            versions: VersionRange::OURS,
        }
        .encode();
        self.queue_to(to, refusal);
    }

    fn on_session_request(
        &mut self,
        from: DeviceId,
        session: SessionId,
        handshake: &[u8],
        wire_version: u8,
    ) {
        let now = Instant::now();
        let is_paired = self.phone_of(from).is_some();
        if !self.limits.admit(from, is_paired, now) {
            return;
        }
        let accepted = {
            let Some(pairings) = self.pairings() else {
                return;
            };
            if let Some((_, keys)) = pairings.phone_by_device(from)
                && wire_version < keys.wire_floor
            {
                tracing::info!(device = %short(from), "a phone asked below its wire version");
                return;
            }
            let accepted = accept_session(&pairings.identity, handshake, |key| {
                pairings
                    .phone_by_key(key)
                    .is_some_and(|(_, keys)| keys.device == from)
            });
            match accepted {
                Ok(accepted) => match pairings.phone_by_key(&accepted.phone_key) {
                    Some((phone, _)) => Some((phone, accepted)),
                    None => return,
                },
                Err(cm_remote::Error::UnknownPhone) => None,
                Err(_) => return,
            }
        };
        let Some((phone, accepted)) = accepted else {
            tracing::info!(device = %short(from), "an unknown phone asked for a session");
            let refusal = WireMessage::SessionRefusal {
                session,
                reason: SessionRefusalReason::UnknownPhone,
                versions: VersionRange::OURS,
            }
            .encode();
            self.queue_to(from, refusal);
            return;
        };
        let limit = self
            .socket
            .as_ref()
            .and_then(|socket| socket.hello)
            .map(|hello| hello.limit);
        let mut channel = Channel::computer(accepted.session, session, protocol_versions());
        if let Some(limit) = limit {
            channel.set_payload_limit(limit);
        }
        let peer = self.peers.entry(phone).or_insert_with(|| Peer::new(from));
        peer.device = from;
        peer.wait_for_hello(channel, now);
        let answer = WireMessage::SessionAnswer {
            session,
            handshake: &accepted.answer,
        }
        .encode();
        self.control.push_back(Queued::Data {
            device: from,
            payload: answer,
            session: Some((phone, session)),
        });
    }

    async fn on_session_frame(&mut self, from: DeviceId, session: SessionId, frame: &[u8]) {
        let Some(phone) = self.phone_of(from) else {
            return;
        };
        let now = Instant::now();
        let Some(peer) = self.peers.get_mut(&phone) else {
            return;
        };
        if peer.pending_session() == Some(session) {
            match peer.receive_pending(frame) {
                Hello::Agreed { version } => self.establish(phone, version, now).await,
                Hello::Dropped(why) => {
                    tracing::info!(phone = %short_phone(phone), why, "a phone's new session failed");
                }
                Hello::Waiting => {}
            }
            return;
        }
        if peer.current_session() != Some(session) {
            return;
        }
        let outcome = peer.receive_current(frame, now);
        if let Some(rotation) = outcome.push_key_accepted {
            self.push_key_accepted(phone, rotation).await;
        }
        if let Some(why) = outcome.ended {
            self.end_session(phone, why).await;
        } else if outcome.is_forgotten {
            self.forget(phone).await;
        }
    }

    /// The phone's hello opened: the new session replaces the current one, unless it agreed
    /// on a version below what the phone paired with.
    async fn establish(&mut self, phone: PhoneId, version: u16, now: Instant) {
        let Some(floor) = self
            .pairings()
            .and_then(|pairings| pairings.phones.get(&phone))
            .map(|keys| keys.protocol_floor)
        else {
            return;
        };
        let capabilities = self.capabilities(phone);
        let Some(peer) = self.peers.get_mut(&phone) else {
            return;
        };
        if version < floor {
            tracing::warn!(phone = %short_phone(phone), version, floor, "a phone's session agreed below its version floor");
            peer.drop_pending();
            return;
        }
        let name = self
            .rows
            .get(&phone)
            .map(|row| row.name.clone())
            .unwrap_or_default();
        let context = SessionContext {
            phone,
            device: peer.device,
            name,
            version,
            keep: self.keep.clone(),
        };
        let session = self
            .services
            .open(&context, Wake(std::sync::Arc::clone(&self.wake)));
        let replaced = peer.promote(capabilities, session, now);
        if let Some(replaced) = replaced {
            replaced.end();
            self.audit(Entry::SessionEnded, Some(phone), RemoteOutcome::Succeeded);
        }
        // Only now, past the hello the relay cannot replay, is the phone known to be there.
        self.online.insert(phone);
        tracing::info!(phone = %short_phone(phone), version, "a phone's session started");
        self.audit(Entry::SessionStarted, Some(phone), RemoteOutcome::Succeeded);
        self.confirm(phone, version).await;
        self.offer_push_key(phone).await;
    }

    pub(super) fn on_undeliverable(&mut self, to: DeviceId, sequence: u32, reason: Undeliverable) {
        let own = self
            .socket
            .as_ref()
            .and_then(|socket| socket.hello)
            .map(|hello| hello.device);
        if sequence == 0 && own == Some(to) {
            tracing::info!(
                ?reason,
                "the phone relay did not take this computer's status"
            );
            return;
        }
        let sent = self.socket.as_ref().and_then(|socket| {
            socket
                .sent
                .iter()
                .find(|sent| sent.sequence == sequence)
                .copied()
        });
        let now = Instant::now();
        if matches!(reason, Undeliverable::Busy | Undeliverable::RateLimited) {
            self.budget.halve(now);
        }
        let Some(sent) = sent else {
            return;
        };
        tracing::info!(phone = %short_phone(sent.phone), ?reason, "the phone relay dropped a frame");
        match reason {
            Undeliverable::Offline => {
                self.online.remove(&sent.phone);
                self.seen.insert(sent.phone, jiff::Timestamp::now());
                self.end_phone(sent.phone, "offline");
            }
            Undeliverable::Busy | Undeliverable::RateLimited => {
                let Some(peer) = self.peers.get_mut(&sent.phone) else {
                    return;
                };
                if peer.pending_session() == Some(sent.session) {
                    peer.drop_pending();
                } else if peer.current_session() == Some(sent.session) {
                    // A frame is missing, so the next one cannot open: the phone reconnects.
                    self.end_phone(sent.phone, "a frame was dropped");
                }
            }
        }
    }
}
