//! What `agy acp` writes, one JSON-RPC message a line. Only what is used here is read, field by
//! field: whatever a later version adds, leaves out or spells otherwise is passed over.

use cm_chat_proto::TurnTokens;
use serde_json::Value;

use crate::conversation::BlockKind;

pub(crate) fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

pub(crate) fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    let entries = value.get(key).and_then(Value::as_array);
    entries.map_or(&[], Vec::as_slice)
}

fn count(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// What went wrong with something asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused<'a> {
    pub(crate) code: i64,
    pub(crate) message: &'a str,
}

impl Refused<'_> {
    /// Nobody is signed in.
    pub(crate) fn is_signed_out(&self) -> bool {
        self.code == -32000
    }

    /// There is no such conversation.
    pub(crate) fn is_missing(&self) -> bool {
        self.code == -32002
    }

    /// The relay did not hand a message over: the conversation plans, and nothing would keep the
    /// model from changing files (`apps/desktop/guest/agy/modes.py`).
    pub(crate) fn is_unguarded(&self) -> bool {
        self.code == -32099
    }

    /// The same, as the relay could not tell in time whether anything would.
    pub(crate) fn is_unsure(&self) -> bool {
        self.code == -32098
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Message<'a> {
    /// To what was asked under this number.
    Answer(u64, Result<&'a Value, Refused<'a>>),
    /// `agy` waits for an answer.
    Request {
        id: &'a Value,
        method: &'a str,
        params: &'a Value,
    },
    Update {
        session: &'a str,
        update: Update<'a>,
    },
}

/// None for what nobody here needs to hear.
pub(crate) fn read(line: &Value) -> Option<Message<'_>> {
    let params = line.get("params").unwrap_or(&Value::Null);
    let id = line.get("id").filter(|id| !id.is_null());
    match (text(line, "method"), id) {
        (Some(method), Some(id)) => Some(Message::Request { id, method, params }),
        (Some("session/update"), None) => Some(Message::Update {
            session: text(params, "sessionId").unwrap_or_default(),
            update: Update::of(params.get("update")?)?,
        }),
        (Some(_), None) => None,
        (None, id) => {
            let outcome = match line.get("error").filter(|error| !error.is_null()) {
                Some(error) => Err(Refused {
                    code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: text(error, "message").unwrap_or_default().trim(),
                }),
                None => Ok(line.get("result").unwrap_or(&Value::Null)),
            };
            Some(Message::Answer(id?.as_u64()?, outcome))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Update<'a> {
    /// Words of the person's: only a conversation's past says them.
    Asked(&'a str),
    /// A piece of a reply or of thinking. A step has at most one of each.
    Said {
        kind: BlockKind,
        step: Option<&'a str>,
        text: &'a str,
    },
    /// A tool begins, or, in the past, stands there finished.
    Call(&'a Value),
    CallChanged(&'a Value),
    Usage(Usage),
    Title(&'a str),
    Mode(&'a str),
    Options(&'a Value),
    /// What a message can begin with.
    Commands(&'a Value),
}

impl<'a> Update<'a> {
    pub(crate) fn of(update: &'a Value) -> Option<Self> {
        let words = || {
            let content = update.get("content")?;
            (text(content, "type") == Some("text")).then(|| text(content, "text"))?
        };
        let said = |kind| {
            Some(Self::Said {
                kind,
                step: text(update, "messageId").filter(|step| !step.is_empty()),
                text: words()?,
            })
        };
        match text(update, "sessionUpdate")? {
            "user_message_chunk" => Some(Self::Asked(words()?)),
            "agent_message_chunk" => said(BlockKind::Text),
            "agent_thought_chunk" => said(BlockKind::Thinking),
            "tool_call" => Some(Self::Call(update)),
            "tool_call_update" => Some(Self::CallChanged(update)),
            "usage_update" => Some(Self::Usage(Usage::of(update))),
            "session_info_update" => {
                let title = text(update, "title")?.trim();
                (!title.is_empty()).then_some(Self::Title(title))
            }
            "current_mode_update" => Some(Self::Mode(text(update, "currentModeId")?)),
            "config_option_update" => Some(Self::Options(update)),
            "available_commands_update" => Some(Self::Commands(update)),
            _ => None,
        }
    }
}

/// How full the context is and, once the model answered in a turn, what that took so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Usage {
    pub(crate) used: u64,
    pub(crate) size: u64,
    pub(crate) turn: Option<TurnTokens>,
}

impl Usage {
    fn of(update: &Value) -> Self {
        let turn = update.pointer("/_meta/antigravity/turnUsage");
        Self {
            used: count(update, "used"),
            size: count(update, "size"),
            turn: turn.and_then(tokens),
        }
    }
}

/// `usage` of an answer to a prompt, or a turn's as it grows. What the model thought is counted
/// in `outputTokens` already.
pub(crate) fn tokens(usage: &Value) -> Option<TurnTokens> {
    usage.is_object().then(|| TurnTokens {
        input: count(usage, "inputTokens"),
        output: count(usage, "outputTokens"),
        cache_read: count(usage, "cachedReadTokens"),
        cache_write: count(usage, "cachedWriteTokens"),
    })
}

/// The number of a step: `step-12`.
pub(crate) fn step_number(step: &str) -> Option<u64> {
    step.strip_prefix("step-")?.parse().ok()
}

pub(crate) fn step_name(number: u64) -> String {
    format!("step-{number}")
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn what_nobody_knows_is_passed_over() {
        for line in [
            json!(null),
            json!([]),
            json!("text"),
            json!({}),
            json!({ "id": "7", "result": {} }),
            json!({ "id": -1, "result": {} }),
            json!({ "id": null, "error": { "code": -32700 } }),
            json!({ "method": "session/later", "params": 3 }),
            json!({ "method": "session/update" }),
            json!({ "method": "session/update", "params": { "update": 3 } }),
            json!({ "method": "session/update", "params": { "update": { "sessionUpdate": "later" } } }),
            json!({ "method": "session/update", "params": { "update": {
                "sessionUpdate": "agent_message_chunk", "content": { "type": "image", "data": "x" },
            } } }),
        ] {
            assert_eq!(read(&line), None, "{line}");
        }
    }

    #[test]
    fn an_answer_is_one_whatever_it_lacks() {
        let line = json!({ "id": 3 });
        assert_eq!(read(&line), Some(Message::Answer(3, Ok(&Value::Null))));
        let line = json!({ "id": 3, "error": { "code": "odd" } });
        let refused = Refused {
            code: 0,
            message: "",
        };
        assert_eq!(read(&line), Some(Message::Answer(3, Err(refused))));
    }

    #[test]
    fn a_step_goes_by_its_number() {
        assert_eq!(step_number("step-12"), Some(12));
        assert_eq!(step_number("step-"), None);
        assert_eq!(step_number("message-1"), None);
        assert_eq!(step_name(12), "step-12");
    }
}
