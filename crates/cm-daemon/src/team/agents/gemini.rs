//! `gemini --output-format stream-json`: one event per line (`init`, `message`, `tool_use`,
//! `tool_result`, `error`, `result`). Written from Gemini CLI's documentation and canned
//! fixtures; no Gemini CLI was installed to check it against (`docs/delegation.md`).

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use super::super::lines::Lines;
use super::super::stream::{self, MAX_ID, Said, is_session_id};

const MAX_OUTSTANDING: usize = 256;
/// Longest answer kept as the report.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;
const MAX_COMPLAINT_CHARS: usize = 300;

#[derive(Debug, Default)]
pub(in crate::team) struct Reader {
    lines: Lines,
    outstanding: HashSet<String>,
    /// What the model said since its last tool call: its final answer at the end.
    answer: String,
    complaint: Option<String>,
    /// What the transcript gets of the lines read so far.
    items: crate::team::live::gemini::GeminiItems,
    transcript: Vec<cm_proto::TeamJobItem>,
}

impl Reader {
    pub(in crate::team) fn push(&mut self, chunk: &[u8]) -> Vec<Said> {
        let mut lines = Vec::new();
        self.lines.push(chunk, |line| lines.push(line.to_vec()));
        lines.iter().filter_map(|line| self.read(line)).collect()
    }

    pub(in crate::team) fn is_mid_step(&self) -> bool {
        !self.outstanding.is_empty()
    }

    pub(in crate::team) fn complaint(&self) -> Option<&str> {
        self.complaint.as_deref()
    }

    pub(in crate::team) fn take_items(&mut self) -> Vec<cm_proto::TeamJobItem> {
        std::mem::take(&mut self.transcript)
    }

    fn read(&mut self, line: &[u8]) -> Option<Said> {
        let value: Value = serde_json::from_slice(line).ok()?;
        self.transcript.extend(self.items.read(&value));
        let event = Event::deserialize(&value).ok()?;
        match event {
            Event::Init { session_id, model } => Some(Said::Started {
                session: session_id.filter(|id| is_session_id(id))?,
                model: model.filter(|model| super::super::limits::model(model).is_ok()),
            }),
            Event::Message { role, content } => {
                if role.as_deref() == Some("assistant")
                    && let Some(content) = content
                    && self.answer.len() + content.len() <= MAX_ANSWER_BYTES
                {
                    self.answer.push_str(&content);
                }
                None
            }
            Event::ToolUse {
                tool_name,
                tool_id,
                parameters,
            } => {
                self.answer.clear();
                if let Some(id) = tool_id.filter(|id| id.len() <= MAX_ID)
                    && self.outstanding.len() < MAX_OUTSTANDING
                {
                    self.outstanding.insert(id);
                }
                let name = tool_name.unwrap_or_default();
                Some(stream::tool_use(claude_name(&name), &parameters))
            }
            Event::ToolResult { tool_id } => {
                if let Some(id) = tool_id {
                    self.outstanding.remove(&id);
                }
                None
            }
            Event::Error { severity, message } => {
                if severity.as_deref() != Some("warning") {
                    self.complaint = message.map(|text| stream::clean(&text, MAX_COMPLAINT_CHARS));
                }
                None
            }
            Event::Result { status, error } => {
                let is_error = status.as_deref() != Some("success");
                let text = if is_error {
                    let message = error.and_then(|error| error.message).unwrap_or_default();
                    self.complaint = Some(stream::clean(&message, MAX_COMPLAINT_CHARS));
                    message
                } else {
                    std::mem::take(&mut self.answer)
                };
                Some(Said::Finished { text, is_error })
            }
            Event::Other => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Event {
    Init {
        session_id: Option<String>,
        model: Option<String>,
    },
    Message {
        role: Option<String>,
        content: Option<String>,
    },
    ToolUse {
        tool_name: Option<String>,
        tool_id: Option<String>,
        #[serde(default)]
        parameters: Value,
    },
    ToolResult {
        tool_id: Option<String>,
    },
    Error {
        severity: Option<String>,
        message: Option<String>,
    },
    Result {
        status: Option<String>,
        error: Option<Failure>,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Failure {
    message: Option<String>,
}

/// Gemini CLI's tools by the names Claude Code gives the same ones, so steps read alike.
pub(in crate::team) fn claude_name(name: &str) -> &str {
    match name {
        "run_shell_command" => "Bash",
        "replace" | "edit" => "Edit",
        "write_file" => "Write",
        "read_file" | "read_many_files" => "Read",
        "glob" => "Glob",
        "search_file_content" | "grep" => "Grep",
        "list_directory" => "LS",
        "web_fetch" => "WebFetch",
        "google_web_search" => "WebSearch",
        other => other,
    }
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

    const SESSION: &str = "c0ffee00-1111-4a5b-9c3d-000000000002";

    #[test]
    fn reads_the_session_steps_and_the_final_answer() {
        let mut reader = Reader::default();
        let said = reader.push(&lines(&[
            json!({"type": "init", "timestamp": "2025-10-10T12:00:00.000Z", "session_id": SESSION, "model": "gemini-2.5-pro"}),
            json!({"type": "message", "role": "user", "content": "Fix the test"}),
            json!({"type": "message", "role": "assistant", "content": "Let me look.", "delta": true}),
            json!({"type": "tool_use", "tool_name": "run_shell_command", "tool_id": "t1", "parameters": {"command": "npm test", "description": "Run tests"}}),
        ]));
        assert_eq!(
            said,
            [
                Said::Started {
                    session: SESSION.into(),
                    model: Some("gemini-2.5-pro".into())
                },
                Said::ToolUse {
                    step: "Bash npm test".into(),
                    host_job: None
                },
            ]
        );
        assert!(reader.is_mid_step());
        let said = reader.push(&lines(&[
            json!({"type": "tool_result", "tool_id": "t1", "status": "success", "output": "ok"}),
            json!({"type": "tool_use", "tool_name": "replace", "tool_id": "t2", "parameters": {"file_path": "/Users/me/repo/src/app/login.ts"}}),
            json!({"type": "tool_result", "tool_id": "t2", "status": "success"}),
            json!({"type": "message", "role": "assistant", "content": "## What I did\n", "delta": true}),
            json!({"type": "message", "role": "assistant", "content": "Fixed it.", "delta": true}),
            json!({"type": "result", "status": "success", "stats": {"total_tokens": 10}}),
        ]));
        assert!(!reader.is_mid_step());
        assert_eq!(
            said,
            [
                Said::ToolUse {
                    step: "Edit .../src/app/login.ts".into(),
                    host_job: None
                },
                Said::Finished {
                    text: "## What I did\nFixed it.".into(),
                    is_error: false
                },
            ]
        );
    }

    #[test]
    fn errors_end_with_what_gemini_said() {
        let mut reader = Reader::default();
        let said = reader.push(&lines(&[
            json!({"type": "error", "severity": "warning", "message": "Loop detected"}),
            json!({"type": "result", "status": "error", "error": {"type": "FatalAuthenticationError", "message": "Please set an Auth method"}}),
        ]));
        assert_eq!(
            said,
            [Said::Finished {
                text: "Please set an Auth method".into(),
                is_error: true
            }]
        );
        assert_eq!(reader.complaint(), Some("Please set an Auth method"));
    }

    #[test]
    fn skips_garbage_bad_sessions_and_oversized_lines() {
        let mut reader = Reader::default();
        let mut output =
            b"Loaded cached credentials.\n{\"type\":\"init\",\"session_id\":\"bad id!\"}\n"
                .to_vec();
        output.extend(vec![b'x'; super::super::super::lines::MAX_LINE + 1]);
        output.push(b'\n');
        output.extend(lines(&[json!({"type": "result", "status": "success"})]));
        assert_eq!(
            reader.push(&output),
            [Said::Finished {
                text: String::new(),
                is_error: false
            }]
        );
    }
}
