//! The messages a channel carries, each `kind: u8 | header_len: u16 | header | body`.
//!
//! The header is a run of fields (see `codec`); the body is opaque. A kind from 0x80 up that this
//! version does not know is skipped; any other unknown kind is refused.

use std::fmt;

use zeroize::Zeroizing;

use super::fragment::MAX_MESSAGE_LEN;
use crate::codec::{FIELD_OVERHEAD, Fields, IGNORABLE, Reader, Writer, no_more, u16_len};
use crate::error::FormatError;
use crate::push::{PushKey, PushKeyOffer, RotationId};
use crate::redact::Length;
use crate::text::{Text, check_text};
use crate::version::ProtocolVersions;

/// Message bodies are wiped from memory when dropped.
pub type Body = Zeroizing<Vec<u8>>;

pub const MAX_METHOD_LEN: usize = 128;
/// The longest message a phone sends: a request whose body is as long as
/// [`MAX_BODY_BYTES`](crate::api::limits::MAX_BODY_BYTES) allows, with the longest header.
pub const MAX_PHONE_MESSAGE_LEN: usize =
    PREFIX_LEN + MAX_HEADER_LEN + crate::api::limits::MAX_BODY_BYTES;
pub const MAX_ERROR_MESSAGE_LEN: usize = 1024;
pub const MAX_PING_LEN: usize = 32;
const MAX_HEADER_LEN: usize = 4096;
const PREFIX_LEN: usize = 3;
const HEADER_CAPACITY: usize = 256;
const NO_BODY: &[u8] = &[];
/// The longest control message: an agreement that lists the most versions and chooses one.
pub(crate) const MAX_CONTROL_LEN: usize =
    PREFIX_LEN + 2 * FIELD_OVERHEAD + 2 * ProtocolVersions::MAX_COUNT + 2;

const HELLO: u8 = 0x01;
const AGREEMENT: u8 = 0x02;
const PING: u8 = 0x03;
const PONG: u8 = 0x04;
const REQUEST: u8 = 0x10;
const RESPONSE: u8 = 0x11;
const EVENT: u8 = 0x12;
const CANCEL: u8 = 0x13;
const PUSH_KEY: u8 = 0x20;
const PUSH_KEY_ACCEPTED: u8 = 0x21;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubscriptionId(pub u64);

/// Its `Debug` output gives the body's length, never what it says.
#[derive(Clone, PartialEq, Eq)]
pub struct Request {
    pub id: RequestId,
    pub method: String,
    pub body: Body,
}

/// Its `Debug` output gives the body's length, never what it says.
#[derive(Clone, PartialEq, Eq)]
pub struct Response {
    pub id: RequestId,
    pub result: Result<Body, RemoteError>,
}

/// Its `Debug` output gives the body's length, never what it says.
#[derive(Clone, PartialEq, Eq)]
pub struct Event {
    pub subscription: SubscriptionId,
    pub sequence: u64,
    pub body: Body,
}

impl fmt::Debug for Request {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Request")
            .field("id", &self.id)
            .field("method", &self.method)
            .field("body", &Length(self.body.len()))
            .finish()
    }
}

impl fmt::Debug for Response {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let result = self.result.as_ref().map(|body| Length(body.len()));
        formatter
            .debug_struct("Response")
            .field("id", &self.id)
            .field("result", &result)
            .finish()
    }
}

impl fmt::Debug for Event {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Event")
            .field("subscription", &self.subscription)
            .field("sequence", &self.sequence)
            .field("body", &Length(self.body.len()))
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteError {
    pub code: ErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    BadRequest,
    UnknownMethod,
    NotFound,
    Forbidden,
    /// Too many requests are in progress; try again later.
    Busy,
    Unavailable,
    Internal,
    /// A code this version does not name, such as one the application defines.
    Other(u16),
}

impl ErrorCode {
    fn value(self) -> u16 {
        match self {
            Self::BadRequest => 1,
            Self::UnknownMethod => 2,
            Self::NotFound => 3,
            Self::Forbidden => 4,
            Self::Busy => 5,
            Self::Unavailable => 6,
            Self::Internal => 7,
            Self::Other(value) => value,
        }
    }

    fn from_value(value: u16) -> Self {
        match value {
            1 => Self::BadRequest,
            2 => Self::UnknownMethod,
            3 => Self::NotFound,
            4 => Self::Forbidden,
            5 => Self::Busy,
            6 => Self::Unavailable,
            7 => Self::Internal,
            other => Self::Other(other),
        }
    }
}

#[derive(Debug)]
pub enum Message {
    Request(Request),
    Response(Response),
    Event(Event),
    /// The sender no longer wants the response to this request.
    Cancel(RequestId),
    /// From the computer only.
    PushKey(PushKeyOffer),
    /// From the phone only.
    PushKeyAccepted(RotationId),
}

/// What the channel handles itself.
#[derive(Debug)]
pub(crate) enum Control {
    Hello(ProtocolVersions),
    Agreement {
        supported: ProtocolVersions,
        chosen: Option<u16>,
    },
    Ping(Vec<u8>),
    Pong(Vec<u8>),
}

#[derive(Debug)]
pub(crate) enum Decoded {
    Control(Control),
    Message(Message),
    /// An ignorable kind from a newer peer.
    Skipped,
}

impl Message {
    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, FormatError> {
        let mut header = Writer::with_capacity(HEADER_CAPACITY);
        let (kind, body): (u8, &[u8]) = match self {
            Self::Request(request) => {
                check_text(&request.method, Text::Token, MAX_METHOD_LEN, "the method")?;
                header.field_u64(1, request.id.0)?;
                header.field(2, request.method.as_bytes())?;
                (REQUEST, request.body.as_slice())
            }
            Self::Response(response) => {
                header.field_u64(1, response.id.0)?;
                match &response.result {
                    Ok(body) => (RESPONSE, body.as_slice()),
                    Err(error) => {
                        check_text(
                            &error.message,
                            Text::Free,
                            MAX_ERROR_MESSAGE_LEN,
                            "the error message",
                        )?;
                        if error.code.value() == 0 {
                            return Err(FormatError::Value("the error code"));
                        }
                        header.field_u16(2, error.code.value())?;
                        header.field(3, error.message.as_bytes())?;
                        (RESPONSE, NO_BODY)
                    }
                }
            }
            Self::Event(event) => {
                header.field_u64(1, event.subscription.0)?;
                header.field_u64(2, event.sequence)?;
                (EVENT, event.body.as_slice())
            }
            Self::Cancel(id) => {
                header.field_u64(1, id.0)?;
                (CANCEL, NO_BODY)
            }
            Self::PushKey(offer) => {
                header.field_u64(1, offer.rotation.0)?;
                header.field(2, offer.key.as_bytes())?;
                (PUSH_KEY, NO_BODY)
            }
            Self::PushKeyAccepted(rotation) => {
                header.field_u64(1, rotation.0)?;
                (PUSH_KEY_ACCEPTED, NO_BODY)
            }
        };
        assemble(kind, header, body)
    }
}

impl Control {
    pub(crate) fn encode(&self) -> Result<Zeroizing<Vec<u8>>, FormatError> {
        let mut header = Writer::with_capacity(HEADER_CAPACITY);
        let (kind, body): (u8, &[u8]) = match self {
            Self::Hello(versions) => {
                header.field(1, &versions.encode())?;
                (HELLO, NO_BODY)
            }
            Self::Agreement { supported, chosen } => {
                header.field(1, &supported.encode())?;
                if let Some(version) = chosen {
                    header.field_u16(2, *version)?;
                }
                (AGREEMENT, NO_BODY)
            }
            Self::Ping(payload) => (PING, ping_payload(payload)?),
            Self::Pong(payload) => (PONG, ping_payload(payload)?),
        };
        assemble(kind, header, body)
    }
}

fn assemble(kind: u8, header: Writer, body: &[u8]) -> Result<Zeroizing<Vec<u8>>, FormatError> {
    let header = header.into_bytes();
    let len = PREFIX_LEN + header.len() + body.len();
    if len > MAX_MESSAGE_LEN {
        return Err(FormatError::TooLong {
            what: "a message",
            limit: MAX_MESSAGE_LEN,
            actual: len,
        });
    }
    let mut writer = Writer::with_capacity(len);
    writer.u8(kind);
    writer.u16(u16_len(header.len(), "a header")?);
    writer.bytes(&header);
    writer.bytes(body);
    Ok(writer.into_bytes())
}

fn ping_payload(payload: &[u8]) -> Result<&[u8], FormatError> {
    if payload.len() > MAX_PING_LEN {
        return Err(FormatError::TooLong {
            what: "a ping",
            limit: MAX_PING_LEN,
            actual: payload.len(),
        });
    }
    Ok(payload)
}

pub(crate) fn decode(message: &[u8]) -> Result<Decoded, FormatError> {
    let mut reader = Reader::new(message);
    let kind = reader.u8()?;
    let header_len = usize::from(reader.u16()?);
    if header_len > MAX_HEADER_LEN {
        return Err(FormatError::TooLong {
            what: "a header",
            limit: MAX_HEADER_LEN,
            actual: header_len,
        });
    }
    let header = reader.take(header_len)?;
    let body = reader.rest();
    let body_of = |body: &[u8]| Zeroizing::new(body.to_vec());
    let decoded = match kind {
        HELLO => {
            let fields = Fields::parse(header, &[1])?;
            no_more(body)?;
            let versions = fields.required(1, "the protocol versions")?;
            Decoded::Control(Control::Hello(ProtocolVersions::decode(versions.bytes())?))
        }
        AGREEMENT => {
            let fields = Fields::parse(header, &[1, 2])?;
            no_more(body)?;
            let supported = fields.required(1, "the protocol versions")?;
            Decoded::Control(Control::Agreement {
                supported: ProtocolVersions::decode(supported.bytes())?,
                chosen: fields
                    .optional(2, "the chosen version")
                    .map(|field| field.u16())
                    .transpose()?,
            })
        }
        PING | PONG => {
            Fields::parse(header, &[])?;
            let payload = ping_payload(body)?.to_vec();
            Decoded::Control(if kind == PING {
                Control::Ping(payload)
            } else {
                Control::Pong(payload)
            })
        }
        REQUEST => {
            let fields = Fields::parse(header, &[1, 2])?;
            Decoded::Message(Message::Request(Request {
                id: RequestId(fields.required(1, "the request id")?.u64()?),
                method: fields
                    .required(2, "the method")?
                    .text(Text::Token, MAX_METHOD_LEN)?,
                body: body_of(body),
            }))
        }
        RESPONSE => {
            let fields = Fields::parse(header, &[1, 2, 3])?;
            let id = RequestId(fields.required(1, "the request id")?.u64()?);
            let result = match fields.optional(2, "the error code") {
                None => Ok(body_of(body)),
                Some(code) => {
                    no_more(body)?;
                    let code = code.u16()?;
                    if code == 0 {
                        return Err(FormatError::Value("the error code"));
                    }
                    Err(RemoteError {
                        code: ErrorCode::from_value(code),
                        message: fields
                            .required(3, "the error message")?
                            .text(Text::Free, MAX_ERROR_MESSAGE_LEN)?,
                    })
                }
            };
            Decoded::Message(Message::Response(Response { id, result }))
        }
        EVENT => {
            let fields = Fields::parse(header, &[1, 2])?;
            Decoded::Message(Message::Event(Event {
                subscription: SubscriptionId(fields.required(1, "the subscription")?.u64()?),
                sequence: fields.required(2, "the sequence number")?.u64()?,
                body: body_of(body),
            }))
        }
        CANCEL => {
            let fields = Fields::parse(header, &[1])?;
            no_more(body)?;
            Decoded::Message(Message::Cancel(RequestId(
                fields.required(1, "the request id")?.u64()?,
            )))
        }
        PUSH_KEY => {
            let fields = Fields::parse(header, &[1, 2])?;
            no_more(body)?;
            Decoded::Message(Message::PushKey(PushKeyOffer {
                rotation: RotationId(fields.required(1, "the rotation")?.u64()?),
                key: PushKey::from_field(fields.required(2, "the push key")?)?,
            }))
        }
        PUSH_KEY_ACCEPTED => {
            let fields = Fields::parse(header, &[1])?;
            no_more(body)?;
            Decoded::Message(Message::PushKeyAccepted(RotationId(
                fields.required(1, "the rotation")?.u64()?,
            )))
        }
        other if other >= IGNORABLE => Decoded::Skipped,
        other => return Err(FormatError::UnknownTag(other)),
    };
    Ok(decoded)
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
