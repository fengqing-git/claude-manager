//! A project's handbook: what 駕駛員 should know each time it takes a goal of the project up.

use std::fmt;

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::words::CrewActor;
use crate::redact::Length;

/// `crew.handbook`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewHandbook {
    pub project: String,
}

/// What 駕駛員 should know each time it takes a goal of the project up. `Debug` leaves the text
/// out.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandbook {
    pub project: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<CrewActor>,
    /// What it said before leads changed it, until the person writes it: the way back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

impl fmt::Debug for CrewHandbook {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CrewHandbook")
            .field("project", &self.project)
            .field("text", &Length(self.text.len()))
            .finish_non_exhaustive()
    }
}

/// `crew.setHandbook`. `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrewHandbook {
    pub project: String,
    pub text: String,
}

impl fmt::Debug for SetCrewHandbook {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SetCrewHandbook")
            .field("project", &self.project)
            .field("text", &Length(self.text.len()))
            .finish()
    }
}
