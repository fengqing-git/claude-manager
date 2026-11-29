//! Claude Code's stream-json read into transcript items: a helper account's `claude -p`, or
//! Claude Code on this computer. One line may hold several items (an assistant message with
//! text and tool calls).

use cm_proto::{TeamJobItem, TeamTodo, TeamTodoStatus};
use serde_json::Value;

use super::bound;

/// Longest id kept: tool call ids, message groups.
pub(in crate::team) const MAX_ID: usize = 128;
/// Most items a task list keeps.
const MAX_TODOS: usize = 100;

pub(in crate::team) fn items(line: &Value) -> Vec<TeamJobItem> {
    let parent = id_of(line.get("parent_tool_use_id"));
    match field(line, "type") {
        Some("system") if field(line, "subtype") == Some("init") => vec![TeamJobItem::Started {
            model: field(line, "model").map(|model| bound::text(model, 200)),
            session: field(line, "session_id").map(|session| bound::text(session, MAX_ID)),
        }],
        Some("assistant") => blocks(line)
            .flat_map(|block| assistant(block, parent.as_ref()))
            .collect(),
        Some("user") if !is_replay(line) => blocks(line).filter_map(tool_result).collect(),
        Some("result") => vec![finished(line)],
        _ => Vec::new(),
    }
}

/// A user message Claude Code read from stdin and says it took (`--replay-user-messages`).
pub(in crate::team) fn is_replay(line: &Value) -> bool {
    field(line, "type") == Some("user")
        && line.get("isReplay").and_then(Value::as_bool) == Some(true)
}

/// The words of a user message: plain text, or its text blocks together.
pub(in crate::team) fn words(line: &Value) -> String {
    match line
        .get("message")
        .and_then(|message| message.get("content"))
    {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter(|block| field(block, "type") == Some("text"))
            .filter_map(|block| field(block, "text"))
            .collect(),
        _ => String::new(),
    }
}

fn assistant(block: &Value, parent: Option<&String>) -> Vec<TeamJobItem> {
    let parent = parent.cloned();
    match field(block, "type") {
        Some("text") => field(block, "text")
            .filter(|text| !text.trim().is_empty())
            .map(|text| TeamJobItem::Text {
                text: bound::text(text, bound::MAX_TEXT),
                group: None,
                parent,
            })
            .into_iter()
            .collect(),
        Some("thinking") => field(block, "thinking")
            .filter(|text| !text.trim().is_empty())
            .map(|text| TeamJobItem::Thinking {
                text: bound::text(text, bound::MAX_TEXT),
                parent,
            })
            .into_iter()
            .collect(),
        Some("tool_use") => {
            let (Some(id), Some(name)) = (id_of(block.get("id")), field(block, "name")) else {
                return Vec::new();
            };
            let input = block.get("input").cloned().unwrap_or(Value::Null);
            let mut items = vec![TeamJobItem::Tool {
                id,
                name: bound::text(name, 200),
                input: bound::value(&input),
                parent,
            }];
            if name == "TodoWrite"
                && let Some(todos) = todos(input.get("todos"))
            {
                items.push(todos);
            }
            items
        }
        _ => Vec::new(),
    }
}

fn tool_result(block: &Value) -> Option<TeamJobItem> {
    if field(block, "type") != Some("tool_result") {
        return None;
    }
    let id = id_of(block.get("tool_use_id"))?;
    let (output, images) = content(block.get("content"));
    Some(TeamJobItem::ToolResult {
        id,
        output: bound::output(&output, bound::MAX_OUTPUT),
        is_error: block.get("is_error").and_then(Value::as_bool) == Some(true),
        images,
    })
}

/// A tool result's text, and how many images it held: plain text, or blocks.
pub(in crate::team) fn content(content: Option<&Value>) -> (String, u32) {
    match content {
        Some(Value::String(text)) => (text.clone(), 0),
        Some(Value::Array(blocks)) => {
            let mut text = String::new();
            let mut images = 0_u32;
            for block in blocks {
                match field(block, "type") {
                    Some("text") => {
                        if !text.is_empty() {
                            text.push('\n');
                        }
                        text.push_str(field(block, "text").unwrap_or_default());
                    }
                    Some("image") => images = images.saturating_add(1),
                    _ => {}
                }
                if text.len() > bound::MAX_OUTPUT * 8 {
                    break;
                }
            }
            (text, images)
        }
        _ => (String::new(), 0),
    }
}

fn finished(line: &Value) -> TeamJobItem {
    let usage = line.get("usage");
    let count = |key: &str| {
        usage
            .and_then(|usage| usage.get(key))
            .and_then(Value::as_u64)
    };
    let input_tokens = [
        "input_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .into_iter()
    .filter_map(count)
    .reduce(u64::saturating_add);
    TeamJobItem::Finished {
        is_error: line.get("is_error").and_then(Value::as_bool) == Some(true),
        text: bound::text(field(line, "result").unwrap_or_default(), bound::MAX_TEXT),
        duration_ms: line.get("duration_ms").and_then(Value::as_u64),
        input_tokens,
        output_tokens: count("output_tokens"),
    }
}

/// A `TodoWrite` list, as Claude Code writes it.
pub(in crate::team) fn todos(list: Option<&Value>) -> Option<TeamJobItem> {
    let items = list?
        .as_array()?
        .iter()
        .take(MAX_TODOS)
        .filter_map(|item| {
            let content = field(item, "content")?;
            let status = match field(item, "status") {
                Some("in_progress") => TeamTodoStatus::InProgress,
                Some("completed") => TeamTodoStatus::Completed,
                _ => TeamTodoStatus::Pending,
            };
            Some(TeamTodo {
                content: bound::text(content, 500),
                status,
                active_form: field(item, "activeForm").map(|text| bound::text(text, 500)),
            })
        })
        .collect();
    Some(TeamJobItem::Todos { items })
}

fn blocks(line: &Value) -> impl Iterator<Item = &Value> {
    line.get("message")
        .and_then(|message| message.get("content"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

pub(in crate::team) fn field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// An id from output: short, without control characters.
pub(in crate::team) fn id_of(value: Option<&Value>) -> Option<String> {
    let id = value?.as_str()?;
    (!id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control))
        .then(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_what_claude_code_says_does_and_reports() {
        let init = json!({"type": "system", "subtype": "init", "session_id": "0b5c-11ee", "model": "claude-opus-4-1", "apiKeySource": "none", "tools": ["Bash"]});
        assert_eq!(
            items(&init),
            [TeamJobItem::Started {
                model: Some("claude-opus-4-1".into()),
                session: Some("0b5c-11ee".into())
            }]
        );
        let said = json!({"type": "assistant", "message": {"id": "msg_1", "content": [
            {"type": "thinking", "thinking": "The test reads the file twice.", "signature": "abc"},
            {"type": "text", "text": "Fixing the reader."},
            {"type": "tool_use", "id": "toolu_1", "name": "Edit", "input": {"file_path": "/r/a.py", "old_string": "a", "new_string": "b"}},
            {"type": "tool_use", "id": "toolu_2", "name": "TodoWrite", "input": {"todos": [
                {"content": "Fix reader", "status": "in_progress", "activeForm": "Fixing reader"},
                {"content": "Run tests", "status": "pending"}
            ]}}
        ]}});
        let items = items(&said);
        assert_eq!(items.len(), 5, "{items:?}");
        assert!(
            matches!(&items[0], TeamJobItem::Thinking { text, .. } if text == "The test reads the file twice.")
        );
        assert!(
            matches!(&items[2], TeamJobItem::Tool { id, name, input, .. }
            if id == "toolu_1" && name == "Edit" && input["new_string"] == "b")
        );
        assert!(
            matches!(&items[4], TeamJobItem::Todos { items } if items.len() == 2
            && items[0].status == TeamTodoStatus::InProgress
            && items[0].active_form.as_deref() == Some("Fixing reader"))
        );
    }

    #[test]
    fn tool_results_keep_text_count_images_and_skip_replays() {
        let result = json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "toolu_1", "is_error": true, "content": [
                {"type": "text", "text": "line one"},
                {"type": "image", "source": {"type": "base64", "data": "AAAA"}},
                {"type": "text", "text": "line two"}
            ]}
        ]}});
        assert_eq!(
            items(&result),
            [TeamJobItem::ToolResult {
                id: "toolu_1".into(),
                output: "line one\nline two".into(),
                is_error: true,
                images: 1
            }]
        );
        let replay = json!({"type": "user", "isReplay": true, "message": {"content": [{"type": "text", "text": "also the docs"}]}});
        assert!(is_replay(&replay));
        assert!(items(&replay).is_empty());
    }

    #[test]
    fn a_result_ends_the_turn_with_its_numbers() {
        let result = json!({"type": "result", "subtype": "success", "is_error": false, "result": "## Done", "duration_ms": 61000,
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 7}});
        assert_eq!(
            items(&result),
            [TeamJobItem::Finished {
                is_error: false,
                text: "## Done".into(),
                duration_ms: Some(61000),
                input_tokens: Some(100),
                output_tokens: Some(7)
            }]
        );
    }

    #[test]
    fn subagent_lines_name_their_parent_and_bad_ids_are_dropped() {
        let line = json!({"type": "assistant", "parent_tool_use_id": "toolu_task", "message": {"content": [
            {"type": "text", "text": "from the subagent"},
            {"type": "tool_use", "id": "x".repeat(MAX_ID + 1), "name": "Read", "input": {}}
        ]}});
        assert_eq!(
            items(&line),
            [TeamJobItem::Text {
                text: "from the subagent".into(),
                group: None,
                parent: Some("toolu_task".into())
            }]
        );
    }
}
