//! A phone that gives up its pairing request while the person at the computer decides says so,
//! so that the computer takes its prompt down at once instead of when it expires.
//!
//! The payload is `version: u8 | 0x08 | proof (32)`. The proof is HMAC-BLAKE2s keyed with the
//! X25519 result of the phone's and the computer's long-term keys, over a label and the
//! handshake hash right after the request, so the phone can send it whether or not the
//! computer's reply has come yet: only the phone that made that request can make it
//! (the relay, or someone with a photo of the QR code, holds neither private key), and it names
//! that one request, so it cannot take down another. A computer that does not know the tag drops
//! it like any payload it cannot read, and its prompt expires as before.

use curve25519_dalek::montgomery::MontgomeryPoint;
use snow::error::InitStage;
use snow::params::NoiseParams;
use snow::resolvers::{CryptoResolver, DefaultResolver};
use zeroize::Zeroizing;

use super::PATTERN;
use crate::error::Error;
use crate::keys::{PublicKey, StaticKeypair};
use crate::wire::{PAIRING_WITHDRAWAL, WIRE_VERSION};

const CONTEXT: &[u8] = b"cm-remote pairing withdrawal v1";
const PROOF_LEN: usize = 32;
// The longest digest any Noise hash has.
const MAX_HASH_LEN: usize = 64;

/// What proves that one pairing request is given up by the phone that made it.
pub(crate) struct Withdrawal(Zeroizing<[u8; PROOF_LEN]>);

impl Withdrawal {
    /// From either side's long-term keys and the handshake hash right after the request.
    pub(crate) fn derive(
        own: &StaticKeypair,
        theirs: &PublicKey,
        handshake_hash: &[u8],
    ) -> Result<Self, Error> {
        let shared = Zeroizing::new(
            MontgomeryPoint(*theirs.as_bytes())
                .mul_clamped(*own.private_bytes())
                .to_bytes(),
        );
        let params: NoiseParams = PATTERN.parse()?;
        let mut hash = DefaultResolver
            .resolve_hash(&params.hash)
            .ok_or(snow::Error::Init(InitStage::GetHashImpl))?;
        let mut data = Vec::with_capacity(CONTEXT.len() + handshake_hash.len());
        data.extend_from_slice(CONTEXT);
        data.extend_from_slice(handshake_hash);
        let mut digest = Zeroizing::new([0u8; MAX_HASH_LEN]);
        hash.hmac(shared.as_slice(), &data, digest.as_mut_slice());
        let mut proof = Zeroizing::new([0u8; PROOF_LEN]);
        proof.copy_from_slice(&digest[..PROOF_LEN]);
        Ok(Self(proof))
    }

    /// The payload the phone sends the computer.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut payload = Vec::with_capacity(2 + PROOF_LEN);
        payload.push(WIRE_VERSION);
        payload.push(PAIRING_WITHDRAWAL);
        payload.extend_from_slice(self.0.as_slice());
        payload
    }

    /// Whether `payload` is this withdrawal, compared in constant time.
    pub(crate) fn matches(&self, payload: &[u8]) -> bool {
        let [version, tag, proof @ ..] = payload else {
            return false;
        };
        if *version != WIRE_VERSION || *tag != PAIRING_WITHDRAWAL || proof.len() != PROOF_LEN {
            return false;
        }
        let difference = proof
            .iter()
            .zip(self.0.iter())
            .fold(0u8, |difference, (left, right)| difference | (left ^ right));
        difference == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::WireMessage;
    use crate::{FormatError, PairingOffer, PairingRequest, PendingPairing, PhoneHello, Platform};

    fn hello() -> PhoneHello {
        PhoneHello {
            device_name: "Pixel 11".to_owned(),
            platform: Platform::Android,
            app_version: "1.0.0".to_owned(),
            protocol_versions: crate::ProtocolVersions::new(&[1]).unwrap(),
        }
    }

    fn requested() -> (StaticKeypair, PairingOffer, PairingRequest, PendingPairing) {
        let computer = StaticKeypair::generate().unwrap();
        let offer = PairingOffer::new(computer.public()).unwrap();
        let phone = StaticKeypair::generate().unwrap();
        let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
        let (pending, _, _) = PendingPairing::receive(&computer, &offer, &message).unwrap();
        (computer, offer, request, pending)
    }

    #[test]
    fn the_phone_that_asked_takes_its_request_back() {
        let (_, _, request, pending) = requested();
        let payload = request.withdraw();
        assert_eq!(payload.len(), 34);
        assert!(pending.is_withdrawn_by(&payload));
    }

    #[test]
    fn a_phone_that_read_the_reply_takes_its_request_back_the_same_way() {
        let computer = StaticKeypair::generate().unwrap();
        let offer = PairingOffer::new(computer.public()).unwrap();
        let phone = StaticKeypair::generate().unwrap();
        let (request, message) = PairingRequest::start(&phone, &offer, &hello()).unwrap();
        let (pending, _, reply) = PendingPairing::receive(&computer, &offer, &message).unwrap();
        let payload = request.read_reply(&reply).unwrap().withdraw();
        assert!(pending.is_withdrawn_by(&payload));
    }

    #[test]
    fn nobody_else_can_take_a_request_back() {
        let (computer, offer, request, pending) = requested();
        let genuine = request.withdraw();
        // Someone with a photo of the QR code asks too, then withdraws their own request.
        let impostor = StaticKeypair::generate().unwrap();
        let (theirs, message) = PairingRequest::start(&impostor, &offer, &hello()).unwrap();
        let (their_pending, _, _) = PendingPairing::receive(&computer, &offer, &message).unwrap();
        let theirs = theirs.withdraw();
        assert!(!pending.is_withdrawn_by(&theirs));
        assert!(their_pending.is_withdrawn_by(&theirs));
        assert!(!their_pending.is_withdrawn_by(&genuine));
        // Nor does a tampered, cut, longer or differently versioned one count.
        for change in 0..genuine.len() {
            let mut tampered = genuine.clone();
            tampered[change] ^= 1;
            assert!(!pending.is_withdrawn_by(&tampered), "{change}");
        }
        assert!(!pending.is_withdrawn_by(&genuine[..33]));
        assert!(!pending.is_withdrawn_by(&[genuine.as_slice(), &[0]].concat()));
        assert!(!pending.is_withdrawn_by(&[]));
    }

    #[test]
    fn an_older_computer_reads_it_as_a_tag_it_does_not_know() {
        let (_, _, request, _) = requested();
        let payload = request.withdraw();
        assert_eq!(
            WireMessage::parse(&payload),
            Err(FormatError::UnknownTag(PAIRING_WITHDRAWAL))
        );
        assert_eq!(crate::refuse_unsupported(&payload), None);
    }
}
