//! What a task works with, as the computer worked it out.

use std::fmt;

use cm_chat_proto::limits::cut_bytes;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::api::limits::CREW_RUNS_BYTES;
use crate::redact::Length;

/// The model, effort and speed of a task: as its program said, else as 駕駛員 or its card chose,
/// else an agent's own settings and, as far as it was read, its own list. What only its worker
/// knows is left out: it reads as its default. `Debug` shows how long each is.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewRunsWith {
    /// The model's id.
    #[serde(
        default,
        deserialize_with = "bounded",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<String>,
    /// Its name to show: of Claude's models the app's own, else as its agent lists it.
    #[serde(
        default,
        deserialize_with = "bounded",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_name: Option<String>,
    /// As its worker names it (`xhigh`); `none` is reasoning turned off.
    #[serde(
        default,
        deserialize_with = "bounded",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<String>,
    /// The model is known to take no effort.
    #[serde(
        default = "yes",
        deserialize_with = "unless_false",
        skip_serializing_if = "is_yes"
    )]
    pub takes_effort: bool,
    /// Codex's speed, when it is above the standard one.
    #[serde(
        default,
        deserialize_with = "bounded",
        skip_serializing_if = "Option::is_none"
    )]
    pub tier: Option<String>,
    /// The speed's name to show.
    #[serde(
        default,
        deserialize_with = "bounded",
        skip_serializing_if = "Option::is_none"
    )]
    pub tier_name: Option<String>,
}

impl Default for CrewRunsWith {
    fn default() -> Self {
        Self {
            model: None,
            model_name: None,
            effort: None,
            takes_effort: true,
            tier: None,
            tier_name: None,
        }
    }
}

impl fmt::Debug for CrewRunsWith {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = |text: &Option<String>| text.as_ref().map(|text| Length(text.len()));
        formatter
            .debug_struct("CrewRunsWith")
            .field("model", &length(&self.model))
            .field("model_name", &length(&self.model_name))
            .field("effort", &length(&self.effort))
            .field("takes_effort", &self.takes_effort)
            .field("tier", &length(&self.tier))
            .field("tier_name", &length(&self.tier_name))
            .finish()
    }
}

/// Cut to what is kept of it; what is no text, or an empty one, is none.
fn bounded<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(text) if !text.trim().is_empty() => {
            Some(cut_bytes(&text, CREW_RUNS_BYTES).to_owned())
        }
        _ => None,
    })
}

fn unless_false<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(Value::deserialize(deserializer)? != Value::Bool(false))
}

fn yes() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_yes(value: &bool) -> bool {
    *value
}
