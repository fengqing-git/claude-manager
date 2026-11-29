//! Gemini CLI's and Antigravity CLI's stream-json read into transcript items, their tools
//! named as Claude Code names them. The model's words arrive in pieces: the pieces of one
//! message share a `group`.

use std::collections::HashSet;

use cm_proto::TeamJobItem;
use serde_json::{Map, Value};

use super::bound;
use super::claude::{field, id_of};
use crate::team::agents::{antigravity, gemini};

const MAX_STEPS: usize = 4096;

/// Gemini CLI's `init`, `message`, `tool_use`, `tool_result`, `error` and `result` events
/// (`agents/gemini.rs`; not checked against a real Gemini CLI).
#[derive(Debug, Default)]
pub(in crate::team) struct GeminiItems {
    /// Counts the model's messages: a tool call ends one.
    message: u32,
    answer: String,
}

impl GeminiItems {
    pub(in crate::team) fn read(&mut self, event: &Value) -> Vec<TeamJobItem> {
        let item = match field(event, "type") {
            Some("init") => TeamJobItem::Started {
                model: field(event, "model").map(|model| bound::text(model, 200)),
                session: id_of(event.get("session_id")),
            },
            Some("message") if field(event, "role") == Some("assistant") => {
                let text = field(event, "content").unwrap_or_default();
                if self.answer.len() < bound::MAX_TEXT * 4 {
                    self.answer.push_str(text);
                }
                TeamJobItem::Text {
                    text: bound::text(text, bound::MAX_TEXT),
                    group: Some(format!("m{}", self.message)),
                    parent: None,
                }
            }
            Some("tool_use") => {
                self.message = self.message.saturating_add(1);
                self.answer.clear();
                let Some(id) = id_of(event.get("tool_id")) else {
                    return Vec::new();
                };
                let name = field(event, "tool_name").unwrap_or_default();
                TeamJobItem::Tool {
                    id,
                    name: bound::text(gemini::claude_name(name), 200),
                    input: bound::value(event.get("parameters").unwrap_or(&Value::Null)),
                    parent: None,
                }
            }
            Some("tool_result") => {
                let Some(id) = id_of(event.get("tool_id")) else {
                    return Vec::new();
                };
                let error = event.get("error").and_then(|error| field(error, "message"));
                let output = error.or_else(|| field(event, "output")).unwrap_or_default();
                TeamJobItem::ToolResult {
                    id,
                    output: bound::output(output, bound::MAX_OUTPUT),
                    is_error: field(event, "status") != Some("success"),
                    images: 0,
                }
            }
            Some("error") => TeamJobItem::Notice {
                text: bound::text(field(event, "message").unwrap_or_default(), 2000),
                is_error: field(event, "severity") != Some("warning"),
            },
            Some("result") => {
                let is_error = field(event, "status") != Some("success");
                let text = if is_error {
                    event
                        .get("error")
                        .and_then(|error| field(error, "message"))
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    std::mem::take(&mut self.answer)
                };
                let stats = event.get("stats");
                let count = |key: &str| {
                    stats
                        .and_then(|stats| stats.get(key))
                        .and_then(Value::as_u64)
                };
                TeamJobItem::Finished {
                    is_error,
                    text: bound::text(&text, bound::MAX_TEXT),
                    duration_ms: count("duration_ms"),
                    input_tokens: count("input_tokens"),
                    output_tokens: count("output_tokens"),
                }
            }
            _ => return Vec::new(),
        };
        vec![item]
    }
}

/// Antigravity CLI's `init`, `step_update` and `result` events (`agents/antigravity.rs`).
#[derive(Debug, Default)]
pub(in crate::team) struct AntigravityItems {
    shown: HashSet<u64>,
    ended: HashSet<u64>,
}

impl AntigravityItems {
    pub(in crate::team) fn read(&mut self, event: &Value) -> Vec<TeamJobItem> {
        match field(event, "event") {
            Some("init") => vec![TeamJobItem::Started {
                model: event
                    .get("init")
                    .and_then(|init| field(init, "model"))
                    .map(|model| bound::text(model, 200)),
                session: id_of(event.get("conversation_id")),
            }],
            Some("step_update") => event
                .get("step_update")
                .map(|step| self.step(step))
                .unwrap_or_default(),
            Some("result") => {
                let Some(result) = event.get("result") else {
                    return Vec::new();
                };
                if field(result, "finished_reason") == Some("interrupted") {
                    return Vec::new();
                }
                let is_error = field(result, "status") != Some("SUCCESS");
                let text = if is_error {
                    field(result, "error")
                } else {
                    field(result, "response")
                };
                vec![TeamJobItem::Finished {
                    is_error,
                    text: bound::text(text.unwrap_or_default(), bound::MAX_TEXT),
                    duration_ms: None,
                    input_tokens: None,
                    output_tokens: None,
                }]
            }
            _ => Vec::new(),
        }
    }

    fn step(&mut self, step: &Value) -> Vec<TeamJobItem> {
        let Some(index) = step.get("step_index").and_then(Value::as_u64) else {
            return Vec::new();
        };
        let id = format!("s{index}");
        match field(step, "step_type") {
            Some("tool") => {
                let mut items = Vec::new();
                let info = step.get("tool_info");
                if !self.shown.contains(&index) && self.shown.len() < MAX_STEPS {
                    self.shown.insert(index);
                    let name = field(step, "tool_name")
                        .or_else(|| info.and_then(|info| field(info, "name")))
                        .unwrap_or_default();
                    let parameters = info
                        .and_then(|info| info.get("parameters"))
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default();
                    items.push(TeamJobItem::Tool {
                        id: id.clone(),
                        name: bound::text(antigravity::claude_name(name), 200),
                        input: bound::value(&input(&parameters)),
                        parent: None,
                    });
                }
                let state = field(step, "state");
                if !antigravity::is_running(state)
                    && self.shown.contains(&index)
                    && !self.ended.contains(&index)
                    && self.ended.len() < MAX_STEPS
                {
                    self.ended.insert(index);
                    let output = info
                        .and_then(|info| field(info, "output").or_else(|| field(info, "result")))
                        .unwrap_or_default();
                    items.push(TeamJobItem::ToolResult {
                        id,
                        output: bound::output(output, bound::MAX_OUTPUT),
                        is_error: state.is_some_and(|state| state != "DONE"),
                        images: 0,
                    });
                }
                items
            }
            Some("agent_response") => field(step, "text_delta")
                .filter(|delta| !delta.is_empty())
                .map(|delta| TeamJobItem::Text {
                    text: bound::text(delta, bound::MAX_TEXT),
                    group: Some(id),
                    parent: None,
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The parameters as Claude Code names them, with the others as Antigravity named them.
fn input(parameters: &Map<String, Value>) -> Value {
    let mut input = parameters.clone();
    if let Value::Object(renamed) = antigravity::claude_parameters(parameters) {
        input.extend(renamed);
    }
    Value::Object(input)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn gemini_pieces_of_one_message_share_a_group() {
        let mut items = GeminiItems::default();
        let read: Vec<TeamJobItem> = [
            json!({"type": "init", "session_id": "c0ffee00-1111", "model": "gemini-2.5-pro"}),
            json!({"type": "message", "role": "user", "content": "Fix the test"}),
            json!({"type": "message", "role": "assistant", "content": "Let me ", "delta": true}),
            json!({"type": "message", "role": "assistant", "content": "look.", "delta": true}),
            json!({"type": "tool_use", "tool_name": "run_shell_command", "tool_id": "t1", "parameters": {"command": "npm test"}}),
            json!({"type": "tool_result", "tool_id": "t1", "status": "error", "error": {"message": "exit 1"}}),
            json!({"type": "message", "role": "assistant", "content": "Fixed.", "delta": true}),
            json!({"type": "result", "status": "success", "stats": {"duration_ms": 900}}),
        ]
        .iter()
        .flat_map(|event| items.read(event))
        .collect();
        assert_eq!(read.len(), 7, "{read:?}");
        let group = |item: &TeamJobItem| match item {
            TeamJobItem::Text { group, .. } => group.clone(),
            _ => None,
        };
        assert_eq!(group(&read[1]), group(&read[2]));
        assert_ne!(group(&read[2]), group(&read[5]));
        assert!(matches!(&read[3], TeamJobItem::Tool { name, .. } if name == "Bash"));
        assert!(
            matches!(&read[4], TeamJobItem::ToolResult { is_error: true, output, .. } if output == "exit 1")
        );
        assert!(
            matches!(&read[6], TeamJobItem::Finished { text, duration_ms: Some(900), .. } if text == "Fixed.")
        );
    }

    #[test]
    fn antigravity_steps_become_calls_results_and_words() {
        let mut items = AntigravityItems::default();
        let step = |index: u64, state: &str, kind: &str, extra: Value| {
            let mut step = json!({"step_index": index, "state": state, "step_type": kind});
            step.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            json!({"event": "step_update", "step_update": step})
        };
        let read: Vec<TeamJobItem> = [
            json!({"event": "init", "conversation_id": "93b82b07", "init": {"model": "agy-deep"}}),
            step(2, "ACTIVE", "tool", json!({"tool_name": "run_command", "tool_info": {"parameters": {"CommandLine": "pytest -q", "Cwd": "/r"}}})),
            step(2, "DONE", "tool", json!({"tool_name": "run_command"})),
            step(2, "DONE", "tool", json!({"tool_name": "run_command"})),
            step(5, "ACTIVE", "agent_response", json!({"text_delta": "Added "})),
            step(5, "DONE", "agent_response", json!({"text_delta": "it."})),
            json!({"event": "result", "result": {"status": "SUCCESS", "response": "Added it."}}),
        ]
        .iter()
        .flat_map(|event| items.read(event))
        .collect();
        assert_eq!(read.len(), 6, "{read:?}");
        assert!(matches!(&read[1], TeamJobItem::Tool { id, name, input, .. }
            if id == "s2" && name == "Bash" && input["command"] == "pytest -q" && input["Cwd"] == "/r"));
        assert!(
            matches!(&read[2], TeamJobItem::ToolResult { id, is_error: false, .. } if id == "s2")
        );
        assert!(matches!(&read[3], TeamJobItem::Text { group: Some(group), .. } if group == "s5"));
        let interrupted = json!({"event": "result", "result": {"status": "ERROR", "finished_reason": "interrupted"}});
        assert!(items.read(&interrupted).is_empty());
    }
}
