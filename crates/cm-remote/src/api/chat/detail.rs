//! What a conversation's stream leaves out for size, read a page at a time: a tool call whole
//! (`chat.toolDetail`) and a background task's whole output (`chat.taskOutput`). Pictures a tool
//! gave back are read with `chat.image`, by the ids [`tool_image_id`] makes.

use std::fmt;

use cm_chat_proto::{ChatRef, ToolDetail};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::redact::Length;

/// `chat.toolDetail`: what a tool call's item holds beyond its one-line summary, from `offset`
/// (a page's `next`, or 0). Needs view, and `fullItems` given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ToolDetailQuery {
    pub chat: ChatRef,
    pub item: String,
    #[serde(default)]
    pub offset: u32,
}

/// One page of `chat.toolDetail`: on the first, what the call was given and what it gave back
/// typed; on every page, a piece of its whole output. At most
/// [`TOOL_DETAIL_PAGE_BYTES`](crate::api::limits::TOOL_DETAIL_PAGE_BYTES) of output, less when the
/// page's JSON would not fit a body.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDetailPage {
    /// What the call was given, bounded as the chat contract bounds a tool's input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
    /// What a call that ended well gave back, typed: a command's streams, a file's change,
    /// sources, a fetched page, the model a subagent ran on. A picture holds no bytes here:
    /// `images` names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<ToolDetail>,
    /// The typed detail was too large for a page: `output` says it in words.
    #[serde(default)]
    pub is_detail_cut: bool,
    /// Ids for `chat.image` of the pictures the call gave back, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// The call's output from the page's offset.
    #[serde(default)]
    pub output: String,
    /// The whole output's length in bytes.
    #[serde(default)]
    pub output_total: u32,
    /// The offset of the next page; none at the end. Pass it back as given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
}

impl fmt::Debug for ToolDetailPage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ToolDetailPage")
            .field("has_input", &self.input.is_some())
            .field("has_detail", &self.detail.is_some())
            .field("is_detail_cut", &self.is_detail_cut)
            .field("images", &self.images.len())
            .field("output", &Length(self.output.len()))
            .field("output_total", &self.output_total)
            .field("next", &self.next)
            .finish()
    }
}

/// `chat.taskOutput`: a background task's whole output, or a subagent's whole answer, from
/// `offset`. Needs view, and `fullItems` given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskOutputQuery {
    pub chat: ChatRef,
    /// A [`PanelTask::id`](super::PanelTask::id).
    pub task: String,
    #[serde(default)]
    pub offset: u32,
}

/// At most [`TASK_OUTPUT_PAGE_BYTES`](crate::api::limits::TASK_OUTPUT_PAGE_BYTES) of output,
/// less when the page's JSON would not fit a body.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOutputPage {
    #[serde(default)]
    pub output: String,
    /// The whole output's length in bytes, as far as it is written yet.
    #[serde(default)]
    pub total: u32,
    /// The task still runs: more may come after the last page.
    #[serde(default)]
    pub is_running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
}

impl fmt::Debug for TaskOutputPage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskOutputPage")
            .field("output", &Length(self.output.len()))
            .field("total", &self.total)
            .field("is_running", &self.is_running)
            .field("next", &self.next)
            .finish()
    }
}

/// What starts the id of a picture a tool call gave back, apart from a message's pictures.
pub const TOOL_IMAGE_PREFIX: &str = "tool:";
/// Image ids, as the chat contract reads them in `chat.image`.
const MAX_IMAGE_ID_CHARS: usize = 256;

/// The `chat.image` id of the `index`th picture the tool call of item `item` gave back; none
/// when the item's id is too long to make one of.
pub fn tool_image_id(item: &str, index: u32) -> Option<String> {
    let id = format!("{TOOL_IMAGE_PREFIX}{index}:{item}");
    (id.len() <= MAX_IMAGE_ID_CHARS && !item.is_empty()).then_some(id)
}

/// The item and the picture's place among the call's pictures a [`tool_image_id`] names.
pub fn parse_tool_image_id(id: &str) -> Option<(&str, u32)> {
    let (index, item) = id.strip_prefix(TOOL_IMAGE_PREFIX)?.split_once(':')?;
    let is_number = !index.is_empty() && index.bytes().all(|byte| byte.is_ascii_digit());
    if !is_number || item.is_empty() {
        return None;
    }
    Some((item, index.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_image_id_leads_back_to_its_item_and_place() {
        let id = tool_image_id("toolu_01:a", 2).unwrap();
        assert_eq!(id, "tool:2:toolu_01:a");
        assert_eq!(parse_tool_image_id(&id), Some(("toolu_01:a", 2)));
        assert_eq!(parse_tool_image_id("tool::x"), None);
        assert_eq!(parse_tool_image_id("tool:1:"), None);
        assert_eq!(parse_tool_image_id("tool:+1:x"), None);
        assert_eq!(parse_tool_image_id("img-1"), None);
        assert_eq!(tool_image_id("", 0), None);
        assert_eq!(tool_image_id(&"x".repeat(MAX_IMAGE_ID_CHARS), 0), None);
    }
}
