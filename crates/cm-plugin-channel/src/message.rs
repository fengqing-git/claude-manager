//! What the frames say: one JSON object each, its shape given by the frame's tag and by who
//! sent it.

use bytes::Bytes;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::error::{ApiError, ExportError};
use crate::frame::{EXTENSION_TAGS, Frame, Tag};

/// The version of this protocol; both ends must speak the same.
pub const PROTOCOL: u32 = 1;

/// How the plugin runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PluginKind {
    /// A WebAssembly component in the plugin host.
    Wasm,
    /// A program of its own.
    Native,
}

/// The plugin's first message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub protocol: u32,
    /// The plugin's slug.
    pub plugin: String,
    /// The plugin's version.
    pub version: String,
    pub kind: PluginKind,
    /// Extensions the plugin asks for; the daemon agrees to those it knows.
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// The daemon's answer to a hello it accepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Welcome {
    pub protocol: u32,
    /// The extensions of the hello that the daemon agrees to.
    #[serde(default)]
    pub extensions: Vec<String>,
}

/// A call of a daemon method or a host service, by its public name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Call {
    /// Chosen by the plugin; the result carries it back.
    pub id: u64,
    pub api: String,
    /// The method's parameters as JSON; `null` for none.
    #[serde(default)]
    pub params: Value,
    /// The account the call acts for, when the plugin says. The daemon finds the account in
    /// `params` itself; this only narrows the call further.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

/// The plugin asks for the events of these names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Subscribe {
    /// Chosen by the plugin. The result carries it back, and so does every event of the
    /// subscription.
    pub id: u64,
    pub events: Vec<String>,
}

/// Why the daemon ended a subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EndReason {
    /// The plugin read too slowly and events were lost: it subscribes again and reads what it
    /// needs afresh.
    Lagged,
    /// Any reason of a later version.
    #[serde(other)]
    Other,
}

/// A subscription ends. From the plugin it drops one; from the daemon it says that the
/// subscription ended without the plugin asking, with a reason.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unsubscribe {
    pub subscription: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<EndReason>,
}

/// One event of a subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventMessage {
    pub subscription: u64,
    /// Its public name.
    pub name: String,
    /// The account it is about, if it is about one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// What it carries, as JSON text; `null` when it carries nothing.
    pub json: String,
}

/// The daemon calls an export of the plugin ([`crate::exports`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invoke {
    /// Chosen by the daemon; the reply carries it back.
    pub id: u64,
    pub export: String,
    /// The export's arguments by name.
    #[serde(default)]
    pub args: Value,
}

/// How bad a log line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// A line for the plugin's log. It has no answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub level: LogLevel,
    pub message: String,
}

/// An answer: `{"id": 1, "ok": …}` or `{"id": 1, "error": {…}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    try_from = "AnswerWire<E>",
    into = "AnswerWire<E>",
    bound = "E: Serialize + DeserializeOwned + Clone"
)]
pub struct Answer<E> {
    pub id: u64,
    pub outcome: Result<Value, E>,
}

/// The daemon's answer to a call or a subscription.
pub type CallResult = Answer<ApiError>;
/// The plugin's answer to an invoke.
pub type Reply = Answer<ExportError>;

impl<E> Answer<E> {
    pub fn new(id: u64, outcome: Result<Value, E>) -> Self {
        Self { id, outcome }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(bound = "E: Serialize + DeserializeOwned")]
struct AnswerWire<E> {
    id: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    ok: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<E>,
}

/// `"ok": null` is an answer without content, not a missing one.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

impl<E> TryFrom<AnswerWire<E>> for Answer<E> {
    type Error = &'static str;

    fn try_from(wire: AnswerWire<E>) -> Result<Self, Self::Error> {
        let outcome = match (wire.ok, wire.error) {
            (Some(ok), None) => Ok(ok),
            (None, Some(error)) => Err(error),
            (Some(_), Some(_)) => return Err("an answer has either `ok` or `error`, not both"),
            (None, None) => return Err("an answer needs `ok` or `error`"),
        };
        Ok(Self {
            id: wire.id,
            outcome,
        })
    }
}

impl<E> From<Answer<E>> for AnswerWire<E> {
    fn from(answer: Answer<E>) -> Self {
        let (ok, error) = match answer.outcome {
            Ok(ok) => (Some(ok), None),
            Err(error) => (None, Some(error)),
        };
        Self {
            id: answer.id,
            ok,
            error,
        }
    }
}

#[derive(Debug, Error)]
pub enum MessageError {
    #[error("unknown frame tag {0:#04x}")]
    UnknownTag(u8),
    #[error("{0:?} frames do not come from this side")]
    WrongDirection(Tag),
    #[error("unreadable {tag:?} message")]
    Json {
        tag: Tag,
        #[source]
        source: serde_json::Error,
    },
}

/// What the plugin sends.
#[derive(Debug, Clone, PartialEq)]
pub enum FromPlugin {
    Hello(Hello),
    Call(Call),
    Subscribe(Subscribe),
    Unsubscribe(Unsubscribe),
    Reply(Reply),
    Log(LogLine),
    /// A frame with a tag of [`EXTENSION_TAGS`], as it came.
    Extension(Frame),
}

/// What the daemon sends.
#[derive(Debug, Clone, PartialEq)]
pub enum FromDaemon {
    Welcome(Welcome),
    Result(CallResult),
    Unsubscribe(Unsubscribe),
    Event(EventMessage),
    Invoke(Invoke),
    /// A frame with a tag of [`EXTENSION_TAGS`], as it came.
    Extension(Frame),
}

fn json_frame(tag: Tag, message: &impl Serialize) -> Result<Frame, serde_json::Error> {
    serde_json::to_vec(message).map(|json| Frame::new(tag, Bytes::from(json)))
}

fn read<T: DeserializeOwned>(tag: Tag, frame: &Frame) -> Result<T, MessageError> {
    serde_json::from_slice(&frame.payload).map_err(|source| MessageError::Json { tag, source })
}

/// The tag of a frame that is not an extension's, or why it cannot be read.
fn known_tag(frame: &Frame) -> Result<Option<Tag>, MessageError> {
    match Tag::from_u8(frame.tag) {
        Some(tag) => Ok(Some(tag)),
        None if EXTENSION_TAGS.contains(&frame.tag) => Ok(None),
        None => Err(MessageError::UnknownTag(frame.tag)),
    }
}

impl FromPlugin {
    pub fn to_frame(&self) -> Result<Frame, serde_json::Error> {
        match self {
            Self::Hello(hello) => json_frame(Tag::Hello, hello),
            Self::Call(call) => json_frame(Tag::Call, call),
            Self::Subscribe(subscribe) => json_frame(Tag::Subscribe, subscribe),
            Self::Unsubscribe(unsubscribe) => json_frame(Tag::Unsubscribe, unsubscribe),
            Self::Reply(reply) => json_frame(Tag::Reply, reply),
            Self::Log(line) => json_frame(Tag::Log, line),
            Self::Extension(frame) => Ok(frame.clone()),
        }
    }

    pub fn from_frame(frame: &Frame) -> Result<Self, MessageError> {
        let Some(tag) = known_tag(frame)? else {
            return Ok(Self::Extension(frame.clone()));
        };
        Ok(match tag {
            Tag::Hello => Self::Hello(read(tag, frame)?),
            Tag::Call => Self::Call(read(tag, frame)?),
            Tag::Subscribe => Self::Subscribe(read(tag, frame)?),
            Tag::Unsubscribe => Self::Unsubscribe(read(tag, frame)?),
            Tag::Reply => Self::Reply(read(tag, frame)?),
            Tag::Log => Self::Log(read(tag, frame)?),
            Tag::Result | Tag::Event | Tag::Invoke => {
                return Err(MessageError::WrongDirection(tag));
            }
        })
    }
}

impl FromDaemon {
    pub fn to_frame(&self) -> Result<Frame, serde_json::Error> {
        match self {
            Self::Welcome(welcome) => json_frame(Tag::Hello, welcome),
            Self::Result(result) => json_frame(Tag::Result, result),
            Self::Unsubscribe(unsubscribe) => json_frame(Tag::Unsubscribe, unsubscribe),
            Self::Event(event) => json_frame(Tag::Event, event),
            Self::Invoke(invoke) => json_frame(Tag::Invoke, invoke),
            Self::Extension(frame) => Ok(frame.clone()),
        }
    }

    pub fn from_frame(frame: &Frame) -> Result<Self, MessageError> {
        let Some(tag) = known_tag(frame)? else {
            return Ok(Self::Extension(frame.clone()));
        };
        Ok(match tag {
            Tag::Hello => Self::Welcome(read(tag, frame)?),
            Tag::Result => Self::Result(read(tag, frame)?),
            Tag::Unsubscribe => Self::Unsubscribe(read(tag, frame)?),
            Tag::Event => Self::Event(read(tag, frame)?),
            Tag::Invoke => Self::Invoke(read(tag, frame)?),
            Tag::Call | Tag::Subscribe | Tag::Reply | Tag::Log => {
                return Err(MessageError::WrongDirection(tag));
            }
        })
    }
}

#[cfg(test)]
#[path = "message_tests.rs"]
mod tests;
