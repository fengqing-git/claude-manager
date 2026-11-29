use std::fmt;

use snow::error::InitStage;
use snow::params::NoiseParams;
use snow::resolvers::{CryptoResolver, DefaultResolver};

use super::PATTERN;
use crate::error::Error;
use crate::keys::PublicKey;

// v2: taken at the end of the handshake, not after its first message.
const CONTEXT: &[u8] = b"cm-remote confirmation v2";
const CODES: u64 = 1_000_000;
// The longest digest any Noise hash has.
const MAX_HASH_LEN: usize = 64;

/// Six digits, shown as "482 913", that the computer and the phone both display while the
/// person at the computer decides whether to allow the pairing.
///
/// Both sides have it once the handshake is complete: the computer when it has written its
/// reply ([`PendingPairing::confirmation_code`]), the phone when it has read it
/// ([`AwaitingGrant::confirmation_code`]); both run the same derivation. It is BLAKE2s, the
/// pairing suite's hash, over a label, the Noise handshake hash at the end of the handshake, the
/// computer's long-term public key and the phone's. That handshake hash covers both public keys,
/// both ephemeral keys, the results of the Diffie-Hellman exchanges, the one-time secret and the
/// encrypted hello, so a change to any of them changes the code. The phone writes its request
/// before it sees the computer's ephemeral key, so whoever writes a request cannot try keys
/// offline until the digits come out as they want: each request gets digits it could not
/// foresee.
///
/// **What matching digits prove**: that the request the computer is about to allow is the one
/// sent by the phone showing the same digits, its key and hello included, made with the QR
/// code's secret for this computer's key. Someone else who holds the secret (from a photo of
/// the QR code) gets digits of their own for a request of their own, which match the real
/// phone's by chance one time in a million; the daemon takes only one request per offer.
///
/// **What they do not prove**: that the hello's name, platform and app version are true; that
/// the phone is the person's; anything when the person does not compare, or compares with a
/// screen they are not holding; anything about the phone's sign-in at the server, which the
/// invite's sign-in code covers. The phone needs no code to trust the computer: the QR code gave
/// it the computer's key, and only the holder of that key can reply.
///
/// [`PendingPairing::confirmation_code`]: crate::PendingPairing::confirmation_code
/// [`AwaitingGrant::confirmation_code`]: crate::AwaitingGrant::confirmation_code
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ConfirmationCode(u32);

impl ConfirmationCode {
    /// From the handshake hash once the handshake is complete.
    pub(crate) fn derive(
        handshake_hash: &[u8],
        computer: &PublicKey,
        phone: &PublicKey,
    ) -> Result<Self, Error> {
        let params: NoiseParams = PATTERN.parse()?;
        let mut hash = DefaultResolver
            .resolve_hash(&params.hash)
            .ok_or(snow::Error::Init(InitStage::GetHashImpl))?;
        hash.input(CONTEXT);
        hash.input(handshake_hash);
        hash.input(computer.as_bytes());
        hash.input(phone.as_bytes());
        let mut digest = [0u8; MAX_HASH_LEN];
        hash.result(&mut digest);
        let mut leading = [0u8; 8];
        leading.copy_from_slice(&digest[..8]);
        // Lossless: below a million. The bias of reducing 64 bits is about 1 in 10^13.
        Ok(Self((u64::from_be_bytes(leading) % CODES) as u32))
    }

    /// The six digits as one number below 1 000 000.
    pub fn value(self) -> u32 {
        self.0
    }
}

impl fmt::Display for ConfirmationCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:03} {:03}", self.0 / 1000, self.0 % 1000)
    }
}

impl fmt::Debug for ConfirmationCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ConfirmationCode({self})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> PublicKey {
        PublicKey::from_bytes(&[byte; 32]).unwrap()
    }

    #[test]
    fn shows_six_digits_in_two_groups() {
        assert_eq!(ConfirmationCode(482_913).to_string(), "482 913");
        assert_eq!(ConfirmationCode(7).to_string(), "000 007");
        assert_eq!(
            format!("{:?}", ConfirmationCode(90_100)),
            "ConfirmationCode(090 100)"
        );
    }

    /// Old and new builds of the daemon and the phone must keep showing the same digits. The
    /// value is BLAKE2s-256 of the inputs as computed elsewhere (Python's `hashlib`).
    #[test]
    fn the_derivation_does_not_change() {
        let code = ConfirmationCode::derive(&[9; 32], &key(1), &key(2)).unwrap();
        assert_eq!(code.to_string(), "299 927");
    }

    #[test]
    fn every_input_moves_the_code() {
        let base = ConfirmationCode::derive(&[9; 32], &key(1), &key(2)).unwrap();
        for other in [
            ConfirmationCode::derive(&[8; 32], &key(1), &key(2)).unwrap(),
            ConfirmationCode::derive(&[9; 32], &key(3), &key(2)).unwrap(),
            ConfirmationCode::derive(&[9; 32], &key(1), &key(3)).unwrap(),
            ConfirmationCode::derive(&[9; 32], &key(2), &key(1)).unwrap(),
        ] {
            assert_ne!(other, base);
            assert!(other.value() < 1_000_000);
        }
    }
}
