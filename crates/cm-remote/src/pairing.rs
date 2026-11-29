//! Pairing a phone with one computer.
//!
//! The computer shows a [`PairingInvite`], which holds a [`PairingOffer`], as a QR code. The phone
//! scans it and sends a first handshake message that only someone holding the offer's one-time
//! secret can produce, carrying its hello. The computer answers it at once with the second
//! message, which carries nothing: the handshake is then complete, and both sides take the
//! [`ConfirmationCode`] from its hash. The phone has to commit to its message before it sees the
//! computer's fresh ephemeral key, so it cannot steer the digits. The person compares the two
//! screens and allows the pairing at the computer; only then does the computer send its
//! [`ComputerGrant`], sealed with the keys the handshake gave, which only that phone can open.
//! From then on each side knows the other's long-term public key.

mod base32;
mod confirmation;
mod invite;
mod payload;
mod withdrawal;

use std::fmt;

use snow::params::NoiseParams;
use snow::{Builder, HandshakeState, TransportState};
use zeroize::Zeroizing;

use crate::error::{Error, FormatError};
use crate::keys::{PublicKey, StaticKeypair};
use crate::random;
use crate::session::TAG_LEN;
use crate::version::ProtocolVersions;
use crate::wire::{PAIRING_REQUEST, binds_wire};
use withdrawal::Withdrawal;

pub use confirmation::ConfirmationCode;
pub use invite::{MAX_INVITE_LEN, MAX_SERVER_LEN, PairingInvite};
pub use payload::{
    COMPUTER_ID_TEXT_LEN, ComputerGrant, ComputerId, MAX_APP_VERSION_LEN, MAX_NAME_LEN,
    MAX_PAIRING_PAYLOAD_LEN, PhoneHello, Platform,
};

// psk1 mixes the one-time secret into the first message, so the computer can tell a phone that
// scanned the code from one that only learned the computer's public key.
const PATTERN: &str = "Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s";
// Then the wire version and the pairing request's tag: phone and computer must be of one version.
// v2: the computer replies before the person decides, and the grant follows sealed.
const PROLOGUE: &[u8] = b"cm-remote pairing v2\x01\x01";
const _: () = assert!(binds_wire(PROLOGUE, PAIRING_REQUEST));
const PSK_LOCATION: u8 = 1;
const SECRET_LEN: usize = 32;
const MESSAGE_LIMIT: usize = 65535;
/// What the handshake adds to the hello: an ephemeral key, the phone's encrypted static key and
/// a tag.
pub(crate) const REQUEST_OVERHEAD: usize = 96;
/// The computer's reply: an ephemeral key and the tag of an empty payload.
pub(crate) const REPLY_LEN: usize = 48;
/// What sealing adds to the grant.
pub(crate) const GRANT_OVERHEAD: usize = TAG_LEN;

/// The computer's key and a one-time secret: the part of a [`PairingInvite`] that the
/// handshake uses. It is good for one pairing; the daemon decides how long it stays valid.
pub struct PairingOffer {
    computer_key: PublicKey,
    secret: Zeroizing<[u8; SECRET_LEN]>,
}

impl PairingOffer {
    pub fn new(computer_key: PublicKey) -> Result<Self, Error> {
        Ok(Self::from_parts(computer_key, random::secret_bytes()?))
    }

    pub(crate) fn from_parts(computer_key: PublicKey, secret: Zeroizing<[u8; SECRET_LEN]>) -> Self {
        Self {
            computer_key,
            secret,
        }
    }

    pub fn computer_key(&self) -> PublicKey {
        self.computer_key
    }

    pub(crate) fn secret(&self) -> &[u8; SECRET_LEN] {
        &self.secret
    }
}

/// Leaves the secret out.
impl fmt::Debug for PairingOffer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PairingOffer")
            .field("computer_key", &self.computer_key)
            .finish_non_exhaustive()
    }
}

/// The phone's side, between sending its request and reading the computer's reply.
pub struct PairingRequest {
    handshake: HandshakeState,
    offered: ProtocolVersions,
    phone_key: PublicKey,
    computer_key: PublicKey,
    withdrawal: Withdrawal,
}

impl PairingRequest {
    /// `hello` is what the computer shows its user before they allow the pairing.
    pub fn start(
        phone: &StaticKeypair,
        offer: &PairingOffer,
        hello: &PhoneHello,
    ) -> Result<(Self, Vec<u8>), Error> {
        let payload = hello.encode()?;
        let mut handshake = builder()?
            .psk(PSK_LOCATION, &offer.secret)?
            .local_private_key(phone.private_bytes())?
            .remote_public_key(offer.computer_key.as_bytes())?
            .build_initiator()?;
        let message = write(&mut handshake, &payload)?;
        let withdrawal =
            Withdrawal::derive(phone, &offer.computer_key, handshake.get_handshake_hash())?;
        let request = Self {
            handshake,
            offered: hello.protocol_versions.clone(),
            phone_key: phone.public(),
            computer_key: offer.computer_key,
            withdrawal,
        };
        Ok((request, message))
    }

    /// Reads the computer's reply ([`PendingPairing::receive`]), which completes the handshake:
    /// only the computer that holds the offer's key can make one that opens. Then there are digits
    /// to show.
    pub fn read_reply(mut self, reply: &[u8]) -> Result<AwaitingGrant, Error> {
        let payload = read(&mut self.handshake, reply)?;
        if !payload.is_empty() {
            return Err(FormatError::TrailingBytes {
                count: payload.len(),
            }
            .into());
        }
        let code = ConfirmationCode::derive(
            self.handshake.get_handshake_hash(),
            &self.computer_key,
            &self.phone_key,
        )?;
        Ok(AwaitingGrant {
            transport: self.handshake.into_transport_mode()?,
            offered: self.offered,
            code,
            withdrawal: self.withdrawal,
        })
    }

    /// Gives the request up before the computer replied, as when the person leaves the screen:
    /// send the payload to the computer, which takes its prompt down.
    pub fn withdraw(self) -> Vec<u8> {
        self.withdrawal.encode()
    }
}

/// The phone's side once the handshake is complete, while the person at the computer decides.
pub struct AwaitingGrant {
    transport: TransportState,
    offered: ProtocolVersions,
    code: ConfirmationCode,
    withdrawal: Withdrawal,
}

impl AwaitingGrant {
    /// What to show while the person at the computer decides; the computer shows the same.
    pub fn confirmation_code(&self) -> ConfirmationCode {
        self.code
    }

    /// Gives the request up before the grant came: the computer takes its prompt down, and a
    /// grant that still arrives cannot be read any more.
    pub fn withdraw(self) -> Vec<u8> {
        self.withdrawal.encode()
    }

    /// Opens the grant ([`PendingPairing::accept`]): what the computer granted.
    pub fn finish(mut self, grant: &[u8]) -> Result<ComputerGrant, Error> {
        let mut payload = Zeroizing::new(vec![0u8; grant.len()]);
        let length = self.transport.read_message(grant, &mut payload)?;
        payload.truncate(length);
        let grant = ComputerGrant::decode(&payload)?;
        if !self.offered.contains(grant.protocol_version) {
            return Err(Error::UnofferedVersion(grant.protocol_version));
        }
        Ok(grant)
    }
}

/// The computer's side, holding a phone's request until the user allows it. Dropping it refuses
/// the pairing: nothing that could open the grant is left.
pub struct PendingPairing {
    transport: TransportState,
    phone_key: PublicKey,
    code: ConfirmationCode,
    withdrawal: Withdrawal,
}

impl PendingPairing {
    /// Fails unless the request was made with this offer's secret. Returns the phone's hello and
    /// the reply to send it now, before the person decides, so that both sides show the digits
    /// of the whole handshake.
    pub fn receive(
        computer: &StaticKeypair,
        offer: &PairingOffer,
        request: &[u8],
    ) -> Result<(Self, PhoneHello, Vec<u8>), Error> {
        let mut handshake = builder()?
            .psk(PSK_LOCATION, &offer.secret)?
            .local_private_key(computer.private_bytes())?
            .build_responder()?;
        let hello = PhoneHello::decode(&read(&mut handshake, request)?)?;
        let phone_key = remote_key(&handshake)?;
        let withdrawal = Withdrawal::derive(computer, &phone_key, handshake.get_handshake_hash())?;
        let reply = write(&mut handshake, &[])?;
        let code = ConfirmationCode::derive(
            handshake.get_handshake_hash(),
            &computer.public(),
            &phone_key,
        )?;
        let pending = Self {
            transport: handshake.into_transport_mode()?,
            phone_key,
            code,
            withdrawal,
        };
        Ok((pending, hello, reply))
    }

    pub fn phone_key(&self) -> PublicKey {
        self.phone_key
    }

    /// What to show next to the phone's hello; the phone that sent it shows the same once it
    /// has read the reply.
    pub fn confirmation_code(&self) -> ConfirmationCode {
        self.code
    }

    /// Whether `payload`, from the relay, is the phone giving up this very request
    /// ([`PairingRequest::withdraw`], [`AwaitingGrant::withdraw`]): then drop it and take the
    /// prompt down. Nothing else counts, so no one but that phone can end a pairing this way.
    pub fn is_withdrawn_by(&self, payload: &[u8]) -> bool {
        self.withdrawal.matches(payload)
    }

    /// Seals the grant; only this phone can open it.
    pub fn accept(mut self, grant: &ComputerGrant) -> Result<Vec<u8>, Error> {
        let payload = grant.encode()?;
        let mut sealed = vec![0u8; payload.len() + GRANT_OVERHEAD];
        let length = self.transport.write_message(&payload, &mut sealed)?;
        sealed.truncate(length);
        Ok(sealed)
    }
}

fn builder<'builder>() -> Result<Builder<'builder>, Error> {
    let params: NoiseParams = PATTERN.parse()?;
    Ok(Builder::new(params).prologue(PROLOGUE)?)
}

pub(crate) fn write(handshake: &mut HandshakeState, payload: &[u8]) -> Result<Vec<u8>, Error> {
    let mut message = vec![0u8; MESSAGE_LIMIT];
    let length = handshake.write_message(payload, &mut message)?;
    message.truncate(length);
    Ok(message)
}

pub(crate) fn read(
    handshake: &mut HandshakeState,
    message: &[u8],
) -> Result<Zeroizing<Vec<u8>>, Error> {
    let mut payload = Zeroizing::new(vec![0u8; MESSAGE_LIMIT]);
    let length = handshake.read_message(message, &mut payload)?;
    payload.truncate(length);
    Ok(payload)
}

pub(crate) fn remote_key(handshake: &HandshakeState) -> Result<PublicKey, Error> {
    let key = handshake.get_remote_static().ok_or(snow::Error::State(
        snow::error::StateProblem::MissingKeyMaterial,
    ))?;
    PublicKey::from_bytes(key)
}

#[cfg(test)]
#[path = "pairing_tests.rs"]
mod tests;
