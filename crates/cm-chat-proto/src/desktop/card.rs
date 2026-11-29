//! What a permission card was given, for the desktop alone: the card item carries the
//! subject, description and detail every viewer shows, never the input itself.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopCardInput {
    /// The card's item id.
    pub card: String,
    /// What the tool was given, each string and the whole bounded as a tool call's input is
    /// ([`crate::limits::bound_tool_input`]): an edit's old and new text, a file's content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
    pub input: Option<Value>,
    /// The CLI would remember the answer if asked.
    #[serde(default)]
    pub can_remember: bool,
}
