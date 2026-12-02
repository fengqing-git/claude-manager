//! Claude Code's `--output-format stream-json`: one JSON object per line from the program, read
//! for what the task needs and nothing else. Lines are untrusted and bounded:
//! unreadable or oversized ones are skipped.

use std::collections::HashSet;

use cm_proto::TeamJobItem;
use serde::Deserialize;
use serde_json::Value;

use super::lines::Lines;
use super::live;

/// Most tool calls waiting for their result that are tracked.
const MAX_OUTSTANDING: usize = 256;
const MAX_STEP_CHARS: usize = 160;
const MAX_DETAIL_CHARS: usize = 100;
pub(crate) const MAX_ID: usize = 128;

/// What one line said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    Started {
        session: String,
        model: Option<String>,
    },
    ToolUse {
        step: String,
    },
    Finished {
        text: String,
        is_error: bool,
    },
    /// Claude Code's reading of one usage window changed (`rate_limit_event`).
    Usage {
        kind: String,
        reading: super::quota::Reading,
    },
}

/// What the transcript gets of the output, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Piece {
    Item(TeamJobItem),
    /// The helper's program took a message written to its stdin; its words.
    Took(String),
}

/// Turns output into what it says, tracking the tool calls under way.
#[derive(Debug, Default)]
pub(crate) struct Reader {
    lines: Lines,
    outstanding: HashSet<String>,
    /// What the transcript gets of the lines read so far.
    pieces: Vec<Piece>,
}

impl Reader {
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Vec<Said> {
        let mut lines = Vec::new();
        self.lines.push(chunk, |line| lines.push(line.to_vec()));
        lines.iter().filter_map(|line| self.read(line)).collect()
    }

    /// Whether a tool call has started without its result yet: the step under way.
    pub(crate) fn is_mid_step(&self) -> bool {
        !self.outstanding.is_empty()
    }

    pub(crate) fn take_pieces(&mut self) -> Vec<Piece> {
        std::mem::take(&mut self.pieces)
    }

    fn read(&mut self, line: &[u8]) -> Option<Said> {
        let value: Value = serde_json::from_slice(line).ok()?;
        if live::claude::is_replay(&value) {
            self.pieces.push(Piece::Took(live::claude::words(&value)));
            return None;
        }
        self.pieces
            .extend(live::claude::items(&value).into_iter().map(Piece::Item));
        if let Some((kind, reading)) =
            super::quota::readings::from_event(&value, jiff::Timestamp::now())
        {
            return Some(Said::Usage { kind, reading });
        }
        let line = Line::deserialize(&value).ok()?;
        match line {
            Line::System {
                subtype,
                session_id,
                model,
            } if subtype.as_deref() == Some("init") => Some(Said::Started {
                session: session_id.filter(|id| is_session_id(id))?,
                model: model.filter(|model| super::limits::model(model).is_ok()),
            }),
            Line::Assistant { message } => {
                let mut step = None;
                for block in message.content.into_blocks() {
                    if let Block::ToolUse { id, name, input } = block {
                        if id.len() <= MAX_ID && self.outstanding.len() < MAX_OUTSTANDING {
                            self.outstanding.insert(id);
                        }
                        step = Some(tool_use(&name, &input));
                    }
                }
                step
            }
            Line::User { message } => {
                for block in message.content.into_blocks() {
                    if let Block::ToolResult { tool_use_id } = block {
                        self.outstanding.remove(&tool_use_id);
                    }
                }
                None
            }
            Line::Result { is_error, result } => Some(Said::Finished {
                text: result.unwrap_or_default(),
                is_error,
            }),
            Line::System { .. } | Line::Other => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    System {
        subtype: Option<String>,
        session_id: Option<String>,
        model: Option<String>,
    },
    Assistant {
        message: Message,
    },
    User {
        message: Message,
    },
    Result {
        #[serde(default)]
        is_error: bool,
        result: Option<String>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Message {
    #[serde(default)]
    content: Content,
}

#[derive(Deserialize, Default)]
#[serde(untagged)]
enum Content {
    Blocks(Vec<Block>),
    #[default]
    None,
    Text(#[allow(dead_code)] serde::de::IgnoredAny),
}

impl Content {
    fn into_blocks(self) -> Vec<Block> {
        match self {
            Self::Blocks(blocks) => blocks,
            Self::None | Self::Text(_) => Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
    },
    #[serde(other)]
    Other,
}

/// Claude Code's, Codex's and Gemini's session ids are UUIDs. One becomes an argument of
/// the next run, so it never starts like an option.
pub(crate) fn is_session_id(id: &str) -> bool {
    id.len() <= MAX_ID
        && id
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// One line such as `Edit src/app.ts`, `Bash cargo test` or `Agent Review the API`.
pub(crate) fn tool_use(name: &str, input: &Value) -> Said {
    let field = |key: &str| input.get(key).and_then(Value::as_str);
    let detail = ["file_path", "notebook_path", "absolute_path", "path"]
        .into_iter()
        .find_map(field)
        .map(short_path)
        .or_else(|| field("command").map(first_line))
        .or_else(|| field("description").map(first_line))
        .or_else(|| field("pattern").map(first_line))
        .or_else(|| field("url").map(first_line))
        .or_else(|| field("query").map(first_line));
    let name = match name {
        "Task" => "Agent",
        other => other,
    };
    let step = match detail {
        Some(detail) => format!("{} {}", clean(name, MAX_DETAIL_CHARS), detail),
        None => clean(name, MAX_DETAIL_CHARS),
    };
    Said::ToolUse {
        step: clean(&step, MAX_STEP_CHARS),
    }
}

/// The last three parts of a path: enough to recognize the file.
pub(crate) fn short_path(path: &str) -> String {
    // Agents on Windows report paths with backslashes.
    let parts: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    let shown = if parts.len() > 3 {
        format!(".../{}", parts[parts.len() - 3..].join("/"))
    } else {
        path.to_owned()
    };
    clean(&shown, MAX_DETAIL_CHARS)
}

pub(crate) fn first_line(text: &str) -> String {
    clean(text.lines().next().unwrap_or_default(), MAX_DETAIL_CHARS)
}

/// At most `limit` characters, without control characters.
pub(crate) fn clean(text: &str, limit: usize) -> String {
    let mut cleaned: String = text
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .take(limit + 1)
        .collect();
    if cleaned.chars().count() > limit {
        cleaned = cleaned.chars().take(limit.saturating_sub(1)).collect();
        cleaned.push('…');
    }
    cleaned.trim().to_owned()
}

/// Like [`clean`], keeping line breaks.
pub(crate) fn clean_lines(text: &str, limit: usize) -> String {
    let cleaned: String = text
        .chars()
        .map(|character| {
            if character.is_control() && character != '\n' {
                ' '
            } else {
                character
            }
        })
        .take(limit)
        .collect();
    cleaned.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn lines(values: &[Value]) -> Vec<u8> {
        values
            .iter()
            .flat_map(|value| format!("{value}\n").into_bytes())
            .collect()
    }

    #[test]
    fn reads_the_session_steps_and_the_result() {
        let mut reader = Reader::default();
        let output = lines(&[
            json!({"type": "system", "subtype": "init", "session_id": "0b5c-11ee", "model": "claude-opus-4-1", "tools": ["Bash"]}),
            json!({"type": "assistant", "message": {"content": [
                {"type": "text", "text": "Looking"},
                {"type": "tool_use", "id": "toolu_1", "name": "Edit", "input": {"file_path": "/Users/me/repo/src/app/main.ts", "old_string": "a"}}
            ]}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_1", "content": "ok"}]}}),
            json!({"type": "assistant", "message": {"content": [
                {"type": "tool_use", "id": "toolu_2", "name": "Bash", "input": {"command": "cargo test\necho done"}}
            ]}}),
            json!({"type": "result", "subtype": "success", "is_error": false, "result": "## Done\nAll good", "session_id": "0b5c-11ee"}),
        ]);
        let said = reader.push(&output);
        assert_eq!(
            said,
            [
                Said::Started {
                    session: "0b5c-11ee".into(),
                    model: Some("claude-opus-4-1".into())
                },
                Said::ToolUse {
                    step: "Edit .../src/app/main.ts".into(),
                },
                Said::ToolUse {
                    step: "Bash cargo test".into(),
                },
                Said::Finished {
                    text: "## Done\nAll good".into(),
                    is_error: false
                },
            ]
        );
        assert!(reader.is_mid_step(), "the Bash call has no result yet");
    }

    #[test]
    fn a_step_is_under_way_until_its_result_arrives() {
        let mut reader = Reader::default();
        reader.push(&lines(&[json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "a", "name": "Task", "input": {"description": "Review the API", "prompt": "…"}}
        ]}})]));
        assert!(reader.is_mid_step());
        // The subagent's own calls finish while the Task call still runs.
        reader.push(&lines(&[
            json!({"type": "assistant", "parent_tool_use_id": "a", "message": {"content": [
                {"type": "tool_use", "id": "b", "name": "Read", "input": {"file_path": "x"}}
            ]}}),
            json!({"type": "user", "parent_tool_use_id": "a", "message": {"content": [{"type": "tool_result", "tool_use_id": "b"}]}}),
        ]));
        assert!(reader.is_mid_step());
        reader.push(&lines(&[json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "a"}]}})]));
        assert!(!reader.is_mid_step());
    }

    #[test]
    fn lines_may_arrive_in_pieces() {
        let mut reader = Reader::default();
        let output = lines(&[json!({"type": "result", "is_error": true, "result": "no"})]);
        let (first, second) = output.split_at(7);
        assert!(reader.push(first).is_empty());
        assert_eq!(
            reader.push(second),
            [Said::Finished {
                text: "no".into(),
                is_error: true
            }]
        );
    }

    #[test]
    fn skips_unreadable_unknown_and_oversized_lines() {
        let mut reader = Reader::default();
        let mut output = b"not json\n{\"type\":\"stream_event\"}\n{\"type\":\"system\",\"subtype\":\"init\",\"session_id\":\"bad id!\"}\n".to_vec();
        output.extend(vec![b'x'; super::super::lines::MAX_LINE + 10]);
        output.push(b'\n');
        output.extend(lines(&[
            json!({"type": "user", "message": {"content": "a prompt"}}),
        ]));
        output.extend(lines(&[json!({"type": "result", "result": "ok"})]));
        assert_eq!(
            reader.push(&output),
            [Said::Finished {
                text: "ok".into(),
                is_error: false
            }]
        );
    }

    #[test]
    fn steps_are_one_bounded_line_without_control_characters() {
        let Said::ToolUse { step, .. } = tool_use(
            "mcp__host__run",
            &json!({"command": format!("\u{1b}[31m{}", "y".repeat(400))}),
        ) else {
            panic!("expected a step");
        };
        assert!(step.chars().count() <= MAX_STEP_CHARS);
        assert!(!step.contains('\u{1b}'));
        assert_eq!(
            tool_use(
                "mcp__host__job_start",
                &json!({"command": "npm run dev", "detached": true})
            ),
            Said::ToolUse {
                step: "mcp__host__job_start npm run dev".into(),
            }
        );
    }
}
