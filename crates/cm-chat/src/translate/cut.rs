//! What the plugin kept of a call's input too long to send whole (`channel.ts`, `bounded`): the
//! start of its JSON as `truncated`, marked with the whole's size as `totalBytes`. A card made of
//! it is never the whole of what is approved, however little of it there is.

use cm_chat_proto::limits::Bounded;
use serde_json::Value;

/// The most of a call's input, as JSON in UTF-16 units, that the plugin sends whole
/// (`channel.ts`, `MAX_INPUT_CHARS`); past it, only that much of the start.
pub const PLUGIN_INPUT_CHARS: usize = 32 * 1024;
/// The plugin's mark on an input it cut: the whole's size in UTF-8 bytes.
const CUT_TOTAL: &str = "totalBytes";

pub(super) struct CutInput<'a> {
    /// The start of the input's JSON.
    pub(super) head: &'a str,
    /// Whether it is the plugin's cut rather than a call's own `truncated` field.
    pub(super) is_cut: bool,
    /// The whole's size in UTF-8 bytes, as the plugin said it.
    total: Option<u64>,
}

impl CutInput<'_> {
    /// The whole's length for what is held of it: what the plugin said of the whole, and at
    /// least one byte more than is held.
    pub(super) fn total_beyond(&self, held: &Bounded) -> u32 {
        let held_bytes = held.total.map_or(held.text.len() as u64, u64::from);
        let total = self.total.unwrap_or(0).max(held_bytes + 1);
        u32::try_from(total).unwrap_or(u32::MAX)
    }
}

/// `{"truncated": "…", "totalBytes": N}`, the plugin's cut. A plugin older than the mark sends
/// `truncated` alone; that is its cut only at its bound (or one unit short of it, where the bound
/// fell inside a character), as no call's own JSON that long is sent unwrapped.
pub(super) fn cut_input(input: &Value) -> Option<CutInput<'_>> {
    let fields = input.as_object()?;
    let head = fields.get("truncated")?.as_str()?;
    match (fields.len(), fields.get(CUT_TOTAL)) {
        (2, Some(total)) => Some(CutInput {
            head,
            is_cut: true,
            total: total.as_u64(),
        }),
        (1, _) => Some(CutInput {
            head,
            is_cut: head.encode_utf16().count() + 1 >= PLUGIN_INPUT_CHARS,
            total: None,
        }),
        _ => None,
    }
}
