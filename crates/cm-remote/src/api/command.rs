//! `chat.command` as a phone sends it: the chat contract's command, whole and unchanged, and
//! beside its fields one of this contract's own: `seen`, for an answer the person gave on a
//! notification, the [`SeenDigest`] of what that notification showed. A phone that does not
//! send it is answered as before.

use std::fmt;

use cm_chat_proto::{ChatCommand, ChatCommandResult};
use serde::{Serialize, Serializer};

use super::method::{ApiRequest, ApiResponse, Call, Method};
use super::seen::SeenDigest;

#[derive(Clone, PartialEq, Eq)]
pub struct PhoneCommand {
    pub command: ChatCommand,
    /// What the notification the person answered on showed of the card; only with an answer.
    pub seen: Option<SeenDigest>,
}

impl From<ChatCommand> for PhoneCommand {
    fn from(command: ChatCommand) -> Self {
        Self {
            command,
            seen: None,
        }
    }
}

impl Serialize for PhoneCommand {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Written<'a> {
            #[serde(flatten)]
            command: &'a ChatCommand,
            #[serde(skip_serializing_if = "Option::is_none")]
            seen: Option<SeenDigest>,
        }
        Written {
            command: &self.command,
            seen: self.seen,
        }
        .serialize(serializer)
    }
}

impl fmt::Debug for PhoneCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PhoneCommand")
            .field("has_seen", &self.seen.is_some())
            .finish_non_exhaustive()
    }
}

/// A phone that has no notification to tie its command to calls with the chat contract's own.
impl Call for ChatCommand {
    const METHOD: Method = Method::Command;
    type Response = ChatCommandResult;

    fn into_request(self) -> ApiRequest {
        ApiRequest::Command(self.into())
    }

    fn from_response(response: ApiResponse) -> Option<ChatCommandResult> {
        match response {
            ApiResponse::Command(result) => Some(result),
            _ => None,
        }
    }
}
