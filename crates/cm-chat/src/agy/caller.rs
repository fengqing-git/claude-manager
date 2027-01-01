//! Who calls a tool of one of the servers this app gives `agy`: every call names its conversation.
//! A subagent's is another one than the conversation it works for, which is named beside it.

use serde_json::Value;

const CONVERSATION: &str = "antigravity.google/conversation_id";
const ROOT: &str = "antigravity.google/root_conversation_id";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyCaller {
    /// The conversation people have open.
    pub conversation: String,
    /// The subagent of it that calls; none where the conversation itself does.
    pub subagent: Option<String>,
}

impl AgyCaller {
    /// By the `_meta` of a `tools/call`; none where `agy` does not say.
    pub fn of(meta: &Value) -> Option<Self> {
        let named = |key: &str| {
            let id = meta.get(key).and_then(Value::as_str);
            id.filter(|id| !id.is_empty()).map(str::to_owned)
        };
        let caller = named(CONVERSATION)?;
        let conversation = named(ROOT).unwrap_or_else(|| caller.clone());
        Some(Self {
            subagent: (caller != conversation).then_some(caller),
            conversation,
        })
    }
}
