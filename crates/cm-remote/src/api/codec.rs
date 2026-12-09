use std::fmt;
use std::str::Utf8Error;

use cm_chat_proto::{RequestError, ViewerRequest};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zeroize::Zeroizing;

use super::error::ApiError;
use super::granted::Granted;
use super::limits::MAX_BODY_BYTES;
use crate::channel::Body;

#[derive(Debug, thiserror::Error)]
pub enum EncodeError {
    #[error("a body could not be written as JSON")]
    Json(#[from] serde_json::Error),
    #[error("a body of {actual} bytes is over the limit of {limit}")]
    TooLarge { limit: usize, actual: usize },
}

/// Why the computer cannot take a phone's request. Its `Debug` output never repeats what the
/// request held.
#[derive(thiserror::Error)]
pub enum DecodeError {
    #[error("a body of {actual} bytes is over the limit of {limit}")]
    TooLarge { limit: usize, actual: usize },
    #[error("the body is not UTF-8")]
    Utf8(#[source] Utf8Error),
    #[error("the body is not of the expected shape")]
    Malformed(#[source] serde_json::Error),
    #[error("the chat contract refuses the request")]
    Chat(#[source] RequestError),
    #[error("the request is refused")]
    Refused(#[source] ApiError),
}

impl DecodeError {
    /// What the phone is told, without anything of what it sent.
    pub fn to_api_error(&self) -> ApiError {
        match self {
            Self::TooLarge { limit, .. } => ApiError::too_large("body", *limit),
            Self::Utf8(_) | Self::Malformed(_) => ApiError::invalid("body"),
            Self::Chat(error) => match error {
                RequestError::Malformed(_) => ApiError::invalid("body"),
                RequestError::Unsupported(what) => ApiError::unsupported(what),
                RequestError::Invalid(field) | RequestError::ControlCharacter(field) => {
                    ApiError::invalid(field)
                }
                RequestError::TooLong { field, limit } => ApiError::too_large(field, *limit),
                RequestError::SlashCommand => ApiError::unsupported("slashCommand"),
                RequestError::Unconfirmed => ApiError::invalid("confirmDangerous"),
            },
            Self::Refused(error) => error.clone(),
        }
    }
}

impl fmt::Debug for DecodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { limit, actual } => formatter
                .debug_struct("TooLarge")
                .field("limit", limit)
                .field("actual", actual)
                .finish(),
            Self::Utf8(error) => formatter.debug_tuple("Utf8").field(error).finish(),
            Self::Malformed(error) => formatter
                .debug_struct("Malformed")
                .field("category", &error.classify())
                .finish_non_exhaustive(),
            Self::Chat(RequestError::Malformed(error)) => formatter
                .debug_struct("Chat::Malformed")
                .field("category", &error.classify())
                .finish_non_exhaustive(),
            Self::Chat(error) => formatter.debug_tuple("Chat").field(error).finish(),
            Self::Refused(error) => formatter.debug_tuple("Refused").field(error).finish(),
        }
    }
}

impl From<ApiError> for DecodeError {
    fn from(error: ApiError) -> Self {
        Self::Refused(error)
    }
}

/// A body as JSON, refused when it would be longer than [`MAX_BODY_BYTES`].
pub(crate) fn encode<T: Serialize>(value: &T) -> Result<Body, EncodeError> {
    let bytes = Zeroizing::new(serde_json::to_vec(value)?);
    if bytes.len() > MAX_BODY_BYTES {
        return Err(EncodeError::TooLarge {
            limit: MAX_BODY_BYTES,
            actual: bytes.len(),
        });
    }
    Ok(bytes)
}

fn text(body: &[u8]) -> Result<&str, DecodeError> {
    if body.len() > MAX_BODY_BYTES {
        return Err(DecodeError::TooLarge {
            limit: MAX_BODY_BYTES,
            actual: body.len(),
        });
    }
    std::str::from_utf8(body).map_err(DecodeError::Utf8)
}

/// One of the chat contract's requests, through its own strict reading.
pub(crate) fn parse_chat<T: ViewerRequest>(body: &[u8]) -> Result<T, DecodeError> {
    cm_chat_proto::parse_request(text(body)?).map_err(DecodeError::Chat)
}

/// One of this contract's requests; strict when `T` refuses unknown fields.
pub(crate) fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, DecodeError> {
    serde_json::from_str(text(body)?).map_err(DecodeError::Malformed)
}

/// A request as the computer reads it from a phone.
pub(crate) trait PhoneRequest: Sized {
    /// As a session that was given nothing beyond the first version reads it.
    fn parse(body: &[u8]) -> Result<Self, DecodeError>;

    /// As a session that `computer.get` gave `granted` reads it: what needs a capability or a
    /// feature is refused unless it was given.
    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let _ = granted;
        Self::parse(body)
    }
}
