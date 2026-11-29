//! The outermost bytes a phone and its computer exchange through the relay.
//!
//! Every payload starts with `version: u8 | tag: u8`; the tags that belong to a session go on
//! with its 8-byte id. Those first bytes and the layout of both refusals never change, so peers
//! of any two versions can still tell each other which versions they speak.
//!
//! | tag  | message          | after the tag                                   |
//! |------|------------------|-------------------------------------------------|
//! | 0x01 | pairing request  | Noise IKpsk1 message 1 (96 bytes + hello)       |
//! | 0x02 | pairing reply    | Noise IKpsk1 message 2 (48 bytes, nothing more) |
//! | 0x03 | pairing refusal  | reason, oldest and newest wire version (1 each) |
//! | 0x04 | session request  | session id (8), Noise IK message 1 (96)         |
//! | 0x05 | session answer   | session id (8), Noise IK message 2 (48)         |
//! | 0x06 | session refusal  | session id (8), reason, oldest, newest          |
//! | 0x07 | session frame    | session id (8), one Noise frame (16..=65535)    |
//! | 0x08 | pairing withdrawal | proof (32)                                    |
//! | 0x09 | pairing grant    | the grant sealed after the handshake (16 + grant) |
//!
//! The computer replies (`0x02`) as soon as it reads a pairing request, before the person
//! decides; the grant (`0x09`) follows only when they allow it. Until 2026-11 the reply carried
//! the grant and there was no `0x09`; that first pairing handshake is gone, so peers built
//! before it refuse each other's pairing messages.
//!
//! Nothing here is authenticated: a refusal could come from the relay, and is only ever shown.
//! A pairing withdrawal is checked by the request it withdraws
//! ([`PendingPairing::is_withdrawn_by`](crate::PendingPairing::is_withdrawn_by)) and
//! [`WireMessage::parse`] leaves it an unknown tag, as code from before it reads it.

use std::fmt;

use crate::codec::{Reader, Writer, write_hex};
use crate::error::{Error, FormatError};
use crate::pairing::{GRANT_OVERHEAD, MAX_PAIRING_PAYLOAD_LEN, REPLY_LEN, REQUEST_OVERHEAD};
use crate::random;
use crate::session::{ANSWER_LEN, FRAME_LIMIT, REQUEST_LEN, TAG_LEN};

pub const WIRE_VERSION: u8 = 1;
/// The longest payload [`WireMessage::parse`] reads: a frame holding a whole Noise message. A
/// [`Channel`](crate::Channel) sends no more than its [`PayloadLimit`](crate::PayloadLimit).
pub const MAX_PAYLOAD_LEN: usize = PREFIX_LEN + SESSION_ID_LEN + FRAME_LIMIT;

pub(crate) const PREFIX_LEN: usize = 2;
pub(crate) const SESSION_ID_LEN: usize = 8;

pub(crate) const PAIRING_REQUEST: u8 = 0x01;
const PAIRING_REPLY: u8 = 0x02;
const PAIRING_REFUSAL: u8 = 0x03;
pub(crate) const SESSION_REQUEST: u8 = 0x04;
const SESSION_ANSWER: u8 = 0x05;
const SESSION_REFUSAL: u8 = 0x06;
const SESSION_FRAME: u8 = 0x07;
pub(crate) const PAIRING_WITHDRAWAL: u8 = 0x08;
const PAIRING_GRANT: u8 = 0x09;

/// Whether a handshake's `prologue` ends in the wire version and the `tag` of the message that
/// opens it, so that a relay that rewrites either breaks the handshake rather than passing it
/// off as another version's or another kind's.
pub(crate) const fn binds_wire(prologue: &[u8], tag: u8) -> bool {
    let len = prologue.len();
    len > PREFIX_LEN && prologue[len - 2] == WIRE_VERSION && prologue[len - 1] == tag
}

/// Tells one session's payloads from those of an earlier one with the same phone, whose frames
/// may still be on their way. It is chosen by the phone and is not secret.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct SessionId([u8; SESSION_ID_LEN]);

impl SessionId {
    pub fn generate() -> Result<Self, Error> {
        random::public_bytes().map(Self)
    }

    pub const fn from_bytes(bytes: [u8; SESSION_ID_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; SESSION_ID_LEN] {
        &self.0
    }
}

impl fmt::Debug for SessionId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "SessionId(")?;
        write_hex(formatter, &self.0)?;
        write!(formatter, ")")
    }
}

/// The wire versions the refusing side speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VersionRange {
    pub oldest: u8,
    pub newest: u8,
}

impl VersionRange {
    pub const OURS: Self = Self {
        oldest: WIRE_VERSION,
        newest: WIRE_VERSION,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingRefusalReason {
    /// The person at the computer said no.
    Declined,
    /// The code was already used or is no longer shown.
    Expired,
    /// The request was not made with the code on screen.
    Invalid,
    UnsupportedVersion,
    /// Another phone is pairing right now.
    Busy,
    /// A reason added by a newer version.
    Other(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRefusalReason {
    /// The computer does not know this phone, or no longer does.
    UnknownPhone,
    UnsupportedVersion,
    /// A reason added by a newer version.
    Other(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireMessage<'a> {
    /// The phone's first pairing handshake message, holding its hello.
    PairingRequest(&'a [u8]),
    /// The computer's handshake reply, which completes the handshake and holds nothing.
    PairingReply(&'a [u8]),
    /// What the computer grants a phone the person allowed, sealed for that phone.
    PairingGrant(&'a [u8]),
    PairingRefusal {
        reason: PairingRefusalReason,
        versions: VersionRange,
    },
    SessionRequest {
        session: SessionId,
        handshake: &'a [u8],
    },
    SessionAnswer {
        session: SessionId,
        handshake: &'a [u8],
    },
    SessionRefusal {
        session: SessionId,
        reason: SessionRefusalReason,
        versions: VersionRange,
    },
    /// One encrypted frame of an established session.
    SessionFrame { session: SessionId, frame: &'a [u8] },
}

impl<'a> WireMessage<'a> {
    pub fn parse(payload: &'a [u8]) -> Result<Self, FormatError> {
        if payload.len() > MAX_PAYLOAD_LEN {
            return Err(FormatError::TooLong {
                what: "a payload",
                limit: MAX_PAYLOAD_LEN,
                actual: payload.len(),
            });
        }
        let mut reader = Reader::new(payload);
        let version = reader.u8()?;
        let tag = reader.u8()?;
        if version == 0 {
            return Err(FormatError::UnsupportedVersion(version));
        }
        match tag {
            PAIRING_REFUSAL => {
                let (reason, versions) = refusal(version, reader)?;
                return Ok(Self::PairingRefusal {
                    reason: pairing_reason(reason),
                    versions,
                });
            }
            SESSION_REFUSAL => {
                let session = SessionId(reader.array()?);
                let (reason, versions) = refusal(version, reader)?;
                return Ok(Self::SessionRefusal {
                    session,
                    reason: session_reason(reason),
                    versions,
                });
            }
            _ => {}
        }
        if version != WIRE_VERSION {
            return Err(FormatError::UnsupportedVersion(version));
        }
        let pairing_range = |overhead| overhead..=overhead + MAX_PAIRING_PAYLOAD_LEN;
        match tag {
            PAIRING_REQUEST => bounded(
                reader.rest(),
                pairing_range(REQUEST_OVERHEAD),
                "a pairing request",
            )
            .map(Self::PairingRequest),
            PAIRING_REPLY => bounded(reader.rest(), REPLY_LEN..=REPLY_LEN, "a pairing reply")
                .map(Self::PairingReply),
            PAIRING_GRANT => bounded(
                reader.rest(),
                pairing_range(GRANT_OVERHEAD),
                "a pairing grant",
            )
            .map(Self::PairingGrant),
            SESSION_REQUEST => Ok(Self::SessionRequest {
                session: SessionId(reader.array()?),
                handshake: bounded(
                    reader.rest(),
                    REQUEST_LEN..=REQUEST_LEN,
                    "a session request",
                )?,
            }),
            SESSION_ANSWER => Ok(Self::SessionAnswer {
                session: SessionId(reader.array()?),
                handshake: bounded(reader.rest(), ANSWER_LEN..=ANSWER_LEN, "a session answer")?,
            }),
            SESSION_FRAME => Ok(Self::SessionFrame {
                session: SessionId(reader.array()?),
                frame: bounded(reader.rest(), TAG_LEN..=FRAME_LIMIT, "a session frame")?,
            }),
            other => Err(FormatError::UnknownTag(other)),
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut writer = Writer::with_capacity(PREFIX_LEN + SESSION_ID_LEN + self.body_len());
        writer.u8(WIRE_VERSION);
        match self {
            Self::PairingRequest(handshake) => {
                writer.u8(PAIRING_REQUEST);
                writer.bytes(handshake);
            }
            Self::PairingReply(handshake) => {
                writer.u8(PAIRING_REPLY);
                writer.bytes(handshake);
            }
            Self::PairingGrant(sealed) => {
                writer.u8(PAIRING_GRANT);
                writer.bytes(sealed);
            }
            Self::PairingRefusal { reason, versions } => {
                writer.u8(PAIRING_REFUSAL);
                write_refusal(&mut writer, pairing_code(*reason), *versions);
            }
            Self::SessionRequest { session, handshake } => {
                writer.u8(SESSION_REQUEST);
                writer.bytes(&session.0);
                writer.bytes(handshake);
            }
            Self::SessionAnswer { session, handshake } => {
                writer.u8(SESSION_ANSWER);
                writer.bytes(&session.0);
                writer.bytes(handshake);
            }
            Self::SessionRefusal {
                session,
                reason,
                versions,
            } => {
                writer.u8(SESSION_REFUSAL);
                writer.bytes(&session.0);
                write_refusal(&mut writer, session_code(*reason), *versions);
            }
            Self::SessionFrame { session, frame } => {
                writer.u8(SESSION_FRAME);
                writer.bytes(&session.0);
                writer.bytes(frame);
            }
        }
        writer.into_bytes().to_vec()
    }

    fn body_len(&self) -> usize {
        match self {
            Self::PairingRequest(bytes)
            | Self::PairingReply(bytes)
            | Self::PairingGrant(bytes)
            | Self::SessionRequest {
                handshake: bytes, ..
            }
            | Self::SessionAnswer {
                handshake: bytes, ..
            }
            | Self::SessionFrame { frame: bytes, .. } => bytes.len(),
            Self::PairingRefusal { .. } | Self::SessionRefusal { .. } => 3,
        }
    }
}

/// The refusal to send back when `payload` is a request in a wire version this side does not
/// speak, so that the other side learns which versions it could use instead.
pub fn refuse_unsupported(payload: &[u8]) -> Option<Vec<u8>> {
    let [version, tag, rest @ ..] = payload else {
        return None;
    };
    if *version == WIRE_VERSION || payload.len() > MAX_PAYLOAD_LEN {
        return None;
    }
    let refusal = match *tag {
        PAIRING_REQUEST => WireMessage::PairingRefusal {
            reason: PairingRefusalReason::UnsupportedVersion,
            versions: VersionRange::OURS,
        },
        SESSION_REQUEST => WireMessage::SessionRefusal {
            session: SessionId(rest.get(..SESSION_ID_LEN)?.try_into().ok()?),
            reason: SessionRefusalReason::UnsupportedVersion,
            versions: VersionRange::OURS,
        },
        _ => return None,
    };
    Some(refusal.encode())
}

fn bounded<'a>(
    bytes: &'a [u8],
    range: std::ops::RangeInclusive<usize>,
    what: &'static str,
) -> Result<&'a [u8], FormatError> {
    if bytes.len() > *range.end() {
        return Err(FormatError::TooLong {
            what,
            limit: *range.end(),
            actual: bytes.len(),
        });
    }
    if bytes.len() < *range.start() {
        return Err(FormatError::Length {
            what,
            actual: bytes.len(),
        });
    }
    Ok(bytes)
}

fn refusal(version: u8, mut reader: Reader<'_>) -> Result<(u8, VersionRange), FormatError> {
    let reason = reader.u8()?;
    let versions = VersionRange {
        oldest: reader.u8()?,
        newest: reader.u8()?,
    };
    if versions.oldest == 0 || versions.oldest > versions.newest {
        return Err(FormatError::Value("the refusing side's versions"));
    }
    // A newer version may say more after the frozen part; what it adds is not ours to read.
    if version <= WIRE_VERSION {
        reader.finish()?;
    }
    Ok((reason, versions))
}

fn write_refusal(writer: &mut Writer, reason: u8, versions: VersionRange) {
    writer.u8(reason);
    writer.u8(versions.oldest);
    writer.u8(versions.newest);
}

fn pairing_code(reason: PairingRefusalReason) -> u8 {
    match reason {
        PairingRefusalReason::Declined => 1,
        PairingRefusalReason::Expired => 2,
        PairingRefusalReason::Invalid => 3,
        PairingRefusalReason::UnsupportedVersion => 4,
        PairingRefusalReason::Busy => 5,
        PairingRefusalReason::Other(code) => code,
    }
}

fn pairing_reason(code: u8) -> PairingRefusalReason {
    match code {
        1 => PairingRefusalReason::Declined,
        2 => PairingRefusalReason::Expired,
        3 => PairingRefusalReason::Invalid,
        4 => PairingRefusalReason::UnsupportedVersion,
        5 => PairingRefusalReason::Busy,
        other => PairingRefusalReason::Other(other),
    }
}

fn session_code(reason: SessionRefusalReason) -> u8 {
    match reason {
        SessionRefusalReason::UnknownPhone => 1,
        SessionRefusalReason::UnsupportedVersion => 2,
        SessionRefusalReason::Other(code) => code,
    }
}

fn session_reason(code: u8) -> SessionRefusalReason {
    match code {
        1 => SessionRefusalReason::UnknownPhone,
        2 => SessionRefusalReason::UnsupportedVersion,
        other => SessionRefusalReason::Other(other),
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
