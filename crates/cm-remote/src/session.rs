//! An encrypted session between a paired phone and its computer.
//!
//! The phone opens it with one message and the computer answers with one. Each connection gets
//! fresh keys, so recording the relay's traffic and later stealing a device's long-term key does
//! not open old sessions.
//!
//! The phone's first message can be replayed by the relay. The computer must not act for a
//! session until the phone has sent something inside it.

use snow::params::NoiseParams;
use snow::{Builder, TransportState};
use zeroize::Zeroizing;

use crate::error::Error;
use crate::keys::{PublicKey, StaticKeypair};
use crate::pairing::{read, remote_key, write};
use crate::wire::{SESSION_REQUEST, binds_wire};

const PATTERN: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
// Then the wire version and the session request's tag: phone and computer must be of one version.
const PROLOGUE: &[u8] = b"cm-remote session v1\x01\x04";
const _: () = assert!(binds_wire(PROLOGUE, SESSION_REQUEST));
pub(crate) const FRAME_LIMIT: usize = 65535;
pub(crate) const TAG_LEN: usize = 16;
// Both handshake messages carry no payload: an ephemeral key, the phone's encrypted static key
// in the request, and one tag each.
pub(crate) const REQUEST_LEN: usize = 96;
pub(crate) const ANSWER_LEN: usize = 48;

/// The most one encrypted frame can carry. A [`Channel`](crate::Channel) seals less, so that a
/// frame with its headers fits the channel's [`PayloadLimit`](crate::PayloadLimit).
pub const MAX_PLAINTEXT_LEN: usize = FRAME_LIMIT - TAG_LEN;

/// The phone's side, between sending its request and reading the computer's answer.
pub struct SessionRequest {
    handshake: snow::HandshakeState,
}

impl SessionRequest {
    pub fn start(phone: &StaticKeypair, computer_key: PublicKey) -> Result<(Self, Vec<u8>), Error> {
        let mut handshake = builder()?
            .local_private_key(phone.private_bytes())?
            .remote_public_key(computer_key.as_bytes())?
            .build_initiator()?;
        let message = write(&mut handshake, &[])?;
        Ok((Self { handshake }, message))
    }

    pub fn finish(mut self, answer: &[u8]) -> Result<Session, Error> {
        read(&mut self.handshake, answer)?;
        Session::new(self.handshake)
    }
}

pub struct AcceptedSession {
    pub session: Session,
    pub answer: Vec<u8>,
    pub phone_key: PublicKey,
}

/// The computer's side. `is_paired` decides whether the phone that made the request may connect;
/// nothing is sent back to one that may not.
pub fn accept_session(
    computer: &StaticKeypair,
    request: &[u8],
    is_paired: impl FnOnce(&PublicKey) -> bool,
) -> Result<AcceptedSession, Error> {
    let mut handshake = builder()?
        .local_private_key(computer.private_bytes())?
        .build_responder()?;
    read(&mut handshake, request)?;
    let phone_key = remote_key(&handshake)?;
    if !is_paired(&phone_key) {
        return Err(Error::UnknownPhone);
    }
    let answer = write(&mut handshake, &[])?;
    Ok(AcceptedSession {
        session: Session::new(handshake)?,
        answer,
        phone_key,
    })
}

/// One direction's frames must be opened in the order they were sealed.
pub struct Session {
    transport: TransportState,
}

impl Session {
    fn new(handshake: snow::HandshakeState) -> Result<Self, Error> {
        Ok(Self {
            transport: handshake.into_transport_mode()?,
        })
    }

    pub fn seal(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, Error> {
        if plaintext.len() > MAX_PLAINTEXT_LEN {
            return Err(Error::TooLong {
                limit: MAX_PLAINTEXT_LEN,
                actual: plaintext.len(),
            });
        }
        let mut frame = vec![0u8; plaintext.len() + TAG_LEN];
        let length = self.transport.write_message(plaintext, &mut frame)?;
        frame.truncate(length);
        Ok(frame)
    }

    pub fn open(&mut self, frame: &[u8]) -> Result<Zeroizing<Vec<u8>>, Error> {
        let mut plaintext = Zeroizing::new(vec![0u8; frame.len()]);
        let length = self.transport.read_message(frame, &mut plaintext)?;
        plaintext.truncate(length);
        Ok(plaintext)
    }
}

fn builder<'builder>() -> Result<Builder<'builder>, Error> {
    let params: NoiseParams = PATTERN.parse()?;
    Ok(Builder::new(params).prologue(PROLOGUE)?)
}

/// A phone's and a computer's ends of one fresh session.
#[cfg(test)]
pub(crate) fn connected() -> (Session, Session) {
    let computer = StaticKeypair::generate().unwrap();
    let phone = StaticKeypair::generate().unwrap();
    let (request, message) = SessionRequest::start(&phone, computer.public()).unwrap();
    let accepted = accept_session(&computer, &message, |key| *key == phone.public()).unwrap();
    assert_eq!(accepted.phone_key, phone.public());
    (request.finish(&accepted.answer).unwrap(), accepted.session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_messages_have_the_sizes_the_wire_format_expects() {
        let computer = StaticKeypair::generate().unwrap();
        let phone = StaticKeypair::generate().unwrap();
        let (_, request) = SessionRequest::start(&phone, computer.public()).unwrap();
        let accepted = accept_session(&computer, &request, |_| true).unwrap();
        assert_eq!(request.len(), REQUEST_LEN);
        assert_eq!(accepted.answer.len(), ANSWER_LEN);
    }

    #[test]
    fn both_sides_read_what_the_other_sealed() {
        let (mut phone, mut computer) = connected();
        let frame = phone.seal(b"approve").unwrap();
        assert_eq!(computer.open(&frame).unwrap().as_slice(), b"approve");
        let frame = computer.seal("已核准".as_bytes()).unwrap();
        assert_eq!(phone.open(&frame).unwrap().as_slice(), "已核准".as_bytes());
    }

    /// A request made under another wire version or for another kind of exchange is refused.
    #[test]
    fn the_handshake_binds_the_wire_version_and_its_kind() {
        let computer = StaticKeypair::generate().unwrap();
        let phone = StaticKeypair::generate().unwrap();
        let params: NoiseParams = PATTERN.parse().unwrap();
        for prologue in [
            &b"cm-remote session v1"[..],
            b"cm-remote session v1\x02\x04",
            b"cm-remote session v1\x01\x01",
        ] {
            let mut handshake = Builder::new(params.clone())
                .prologue(prologue)
                .unwrap()
                .local_private_key(phone.private_bytes())
                .unwrap()
                .remote_public_key(computer.public().as_bytes())
                .unwrap()
                .build_initiator()
                .unwrap();
            let request = write(&mut handshake, &[]).unwrap();
            assert!(
                accept_session(&computer, &request, |_| true).is_err(),
                "{prologue:?}"
            );
        }
    }

    #[test]
    fn a_phone_that_is_not_paired_gets_no_answer() {
        let computer = StaticKeypair::generate().unwrap();
        let stranger = StaticKeypair::generate().unwrap();
        let (_, message) = SessionRequest::start(&stranger, computer.public()).unwrap();
        assert!(matches!(
            accept_session(&computer, &message, |_| false),
            Err(Error::UnknownPhone)
        ));
    }

    #[test]
    fn a_frame_cannot_be_replayed_or_altered() {
        let (mut phone, mut computer) = connected();
        let frame = phone.seal(b"approve").unwrap();
        assert!(computer.open(&frame).is_ok());
        assert!(computer.open(&frame).is_err());

        let mut altered = phone.seal(b"approve").unwrap();
        altered[0] ^= 1;
        assert!(computer.open(&altered).is_err());
    }

    #[test]
    fn two_sessions_of_the_same_pair_use_different_keys() {
        let computer = StaticKeypair::generate().unwrap();
        let phone = StaticKeypair::generate().unwrap();
        let mut sessions = Vec::new();
        for _ in 0..2 {
            let (request, message) = SessionRequest::start(&phone, computer.public()).unwrap();
            let accepted = accept_session(&computer, &message, |_| true).unwrap();
            sessions.push((request.finish(&accepted.answer).unwrap(), accepted.session));
        }
        let frame = sessions[0].0.seal(b"hello").unwrap();
        assert!(sessions[1].1.open(&frame).is_err());
    }

    #[test]
    fn a_full_frame_fits_and_one_byte_more_does_not() {
        let (mut phone, mut computer) = connected();
        let frame = phone.seal(&vec![7u8; MAX_PLAINTEXT_LEN]).unwrap();
        assert_eq!(computer.open(&frame).unwrap().len(), MAX_PLAINTEXT_LEN);
        assert!(matches!(
            phone.seal(&vec![7u8; MAX_PLAINTEXT_LEN + 1]),
            Err(Error::TooLong { .. })
        ));
    }
}
