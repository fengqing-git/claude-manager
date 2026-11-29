//! `agy --output-format stream-json`: one event per line, named by `event`: `init` (with the
//! `conversation_id` that `--conversation` resumes and, when one was given, `init.model`),
//! `step_update` (a step's `step_index`, `state` such as `ACTIVE` or `DONE`, `step_type` such
//! as `tool` or `agent_response`, `tool_name`, `tool_info.parameters`, `text_delta`) and
//! `result` (`status` `SUCCESS` or `ERROR`, `response`, `error`, `finished_reason`). Recorded
//! from Antigravity CLI 1.5.8 on this computer (`docs/delegation.md`).

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Map, Value};

use super::super::lines::Lines;
use super::super::stream::{self, Said, is_session_id};

const MAX_OUTSTANDING: usize = 256;
/// Longest answer kept as the report.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;
const MAX_COMPLAINT_CHARS: usize = 300;
/// Steps followed; later ones are still read, only not told apart.
const MAX_STEPS: usize = 4096;

#[derive(Debug, Default)]
pub(in crate::team) struct Reader {
    lines: Lines,
    /// Tool steps that started and have not ended.
    outstanding: HashSet<u64>,
    /// Tool steps already shown, so a step that reports again is not shown twice.
    shown: HashSet<u64>,
    /// What the model said since its last tool call, in case the result carries no answer.
    answer: String,
    complaint: Option<String>,
    /// What the transcript gets of the lines read so far.
    items: crate::team::live::gemini::AntigravityItems,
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
            Event::Init {
                conversation_id,
                init,
            } => Some(Said::Started {
                session: conversation_id.filter(|id| is_session_id(id))?,
                model: init
                    .and_then(|init| init.model)
                    .filter(|model| super::super::limits::model(model).is_ok()),
            }),
            Event::StepUpdate { step_update: step } => self.step(step),
            Event::Result { result } => self.finish(result),
            Event::Other => None,
        }
    }

    fn step(&mut self, step: Step) -> Option<Said> {
        match step.step_type.as_deref() {
            Some("tool") => {
                let index = step.step_index?;
                if is_running(step.state.as_deref()) {
                    if self.outstanding.len() < MAX_OUTSTANDING {
                        self.outstanding.insert(index);
                    }
                } else {
                    self.outstanding.remove(&index);
                }
                if self.shown.contains(&index) || self.shown.len() >= MAX_STEPS {
                    return None;
                }
                self.shown.insert(index);
                self.answer.clear();
                let name = step
                    .tool_name
                    .or_else(|| step.tool_info.as_ref().and_then(|info| info.name.clone()))
                    .unwrap_or_default();
                let parameters = step
                    .tool_info
                    .and_then(|info| info.parameters)
                    .unwrap_or_default();
                Some(stream::tool_use(
                    claude_name(&name),
                    &claude_parameters(&parameters),
                ))
            }
            Some("agent_response") => {
                if let Some(delta) = step.text_delta
                    && self.answer.len() + delta.len() <= MAX_ANSWER_BYTES
                {
                    self.answer.push_str(&delta);
                }
                None
            }
            _ => None,
        }
    }

    fn finish(&mut self, result: Outcome) -> Option<Said> {
        // A pause or Ctrl+C: the conversation goes on later, nothing was reported.
        if result.finished_reason.as_deref() == Some("interrupted") {
            return None;
        }
        let is_error = result.status.as_deref() != Some("SUCCESS");
        let text = if is_error {
            let error = result.error.unwrap_or_default();
            self.complaint = Some(stream::clean(&error, MAX_COMPLAINT_CHARS));
            error
        } else {
            result
                .response
                .filter(|response| {
                    !response.trim().is_empty() && response.len() <= MAX_ANSWER_BYTES
                })
                .unwrap_or_else(|| std::mem::take(&mut self.answer))
        };
        Some(Said::Finished { text, is_error })
    }
}

/// A step that is still under way; anything else (`DONE`, an error, a cancel) ended it.
pub(in crate::team) fn is_running(state: Option<&str>) -> bool {
    matches!(state, Some("ACTIVE" | "PENDING" | "RUNNING" | "WAITING"))
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Init {
        conversation_id: Option<String>,
        init: Option<Init>,
    },
    StepUpdate {
        step_update: Step,
    },
    Result {
        result: Outcome,
    },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Init {
    model: Option<String>,
}

#[derive(Deserialize)]
struct Step {
    step_index: Option<u64>,
    state: Option<String>,
    step_type: Option<String>,
    tool_name: Option<String>,
    tool_info: Option<ToolInfo>,
    text_delta: Option<String>,
}

#[derive(Deserialize)]
struct ToolInfo {
    name: Option<String>,
    parameters: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
struct Outcome {
    status: Option<String>,
    response: Option<String>,
    error: Option<String>,
    finished_reason: Option<String>,
}

/// Antigravity's tools by the names Claude Code gives the same ones, so steps read alike.
pub(in crate::team) fn claude_name(name: &str) -> &str {
    match name {
        "run_command" => "Bash",
        "read_file" | "view_file" => "Read",
        "write_file" | "write_to_file" => "Write",
        "replace_file_content" | "multi_replace_file_content" | "sed_file" => "Edit",
        "grep_search" => "Grep",
        "find_by_name" => "Glob",
        "list_dir" => "LS",
        "read_url_content" => "WebFetch",
        "search_web" => "WebSearch",
        "invoke_subagent" => "Agent",
        other => other,
    }
}

/// Its parameters under the names Claude Code's have, for the step's detail.
pub(in crate::team) fn claude_parameters(parameters: &Map<String, Value>) -> Value {
    let renamed = parameters.iter().filter_map(|(key, value)| {
        let name = match key.as_str() {
            "CommandLine" => "command",
            "Path" | "AbsolutePath" | "TargetFile" | "File" | "FilePath" => "file_path",
            "DirectoryPath" => "path",
            "Query" => "query",
            "Pattern" => "pattern",
            "Url" => "url",
            _ => return None,
        };
        Some((name.to_owned(), value.clone()))
    });
    Value::Object(renamed.collect())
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

    const CONVERSATION: &str = "93b82b07-b924-49ad-8c69-d7cdaea9c07a";

    fn step(index: u64, state: &str, kind: &str, extra: Value) -> Value {
        let mut step = json!({"conversation_id": CONVERSATION, "step_index": index, "state": state, "step_type": kind});
        if let (Some(step), Some(extra)) = (step.as_object_mut(), extra.as_object()) {
            step.extend(extra.clone());
        }
        json!({"event": "step_update", "step_update": step})
    }

    /// As Antigravity CLI 1.5.8 printed it for a task that ran a command and edited a file.
    #[test]
    fn reads_the_conversation_steps_and_the_answer() {
        let mut reader = Reader::default();
        let tool = |index, state, name: &str, parameters: Value| {
            step(
                index,
                state,
                "tool",
                json!({"tool_name": name, "tool_info": {"name": name, "parameters": parameters}}),
            )
        };
        let said = reader.push(&lines(&[
            json!({"event": "init", "conversation_id": CONVERSATION, "init": {"cwd": "/r", "model": "gemini-3.8-flash-low", "permission_mode": "always-proceed", "tools": ["run_command"]}}),
            step(0, "DONE", "user_input", json!({})),
            step(1, "DONE", "agent_response", json!({"usage": {"total_tokens": 9}})),
            tool(2, "ACTIVE", "run_command", json!({"CommandLine": "python3 -m pytest -q"})),
        ]));
        assert_eq!(
            said,
            [
                Said::Started {
                    session: CONVERSATION.into(),
                    model: Some("gemini-3.8-flash-low".into())
                },
                Said::ToolUse {
                    step: "Bash python3 -m pytest -q".into(),
                    host_job: None
                },
            ]
        );
        assert!(reader.is_mid_step());
        let said = reader.push(&lines(&[
            tool(2, "DONE", "run_command", json!({"CommandLine": "python3 -m pytest -q"})),
            tool(4, "ACTIVE", "write_file", json!({"Path": "/Users/me/repo/src/app/calc.py"})),
            tool(4, "DONE", "write_file", json!({"Path": "/Users/me/repo/src/app/calc.py"})),
            step(5, "ACTIVE", "agent_response", json!({"text_delta": "Added "})),
            step(5, "DONE", "agent_response", json!({"text_delta": "it.\n"})),
            json!({"event": "result", "result": {"conversation_id": CONVERSATION, "status": "SUCCESS", "response": "Added subtract.\n", "num_turns": 1}}),
        ]));
        assert!(!reader.is_mid_step());
        assert_eq!(
            said,
            [
                Said::ToolUse {
                    step: "Write .../src/app/calc.py".into(),
                    host_job: None
                },
                Said::Finished {
                    text: "Added subtract.\n".into(),
                    is_error: false
                },
            ]
        );
    }

    #[test]
    fn a_tool_seen_only_when_done_still_shows_once() {
        let mut reader = Reader::default();
        let said = reader.push(&lines(&[step(
            3,
            "DONE",
            "tool",
            json!({"tool_name": "grep_search", "tool_info": {"parameters": {"Query": "TODO", "SearchPath": "/r"}}}),
        )]));
        assert_eq!(
            said,
            [Said::ToolUse {
                step: "Grep TODO".into(),
                host_job: None
            }]
        );
        assert!(!reader.is_mid_step());
    }

    #[test]
    fn without_a_response_the_last_words_are_the_answer() {
        let mut reader = Reader::default();
        let said = reader.push(&lines(&[
            step(1, "ACTIVE", "agent_response", json!({"text_delta": "All "})),
            step(1, "DONE", "agent_response", json!({"text_delta": "done."})),
            json!({"event": "result", "result": {"status": "SUCCESS", "response": ""}}),
        ]));
        assert_eq!(
            said,
            [Said::Finished {
                text: "All done.".into(),
                is_error: false
            }]
        );
    }

    #[test]
    fn errors_end_with_what_it_said_and_an_interrupt_reports_nothing() {
        let mut reader = Reader::default();
        let said = reader.push(&lines(&[json!({"event": "result", "result": {
            "status": "ERROR", "response": "", "error": "You are not signed in. Run agy and sign in.",
            "finished_reason": "error"}})]));
        assert_eq!(
            said,
            [Said::Finished {
                text: "You are not signed in. Run agy and sign in.".into(),
                is_error: true
            }]
        );
        assert_eq!(
            reader.complaint(),
            Some("You are not signed in. Run agy and sign in.")
        );
        let mut paused = Reader::default();
        let said = paused.push(&lines(&[
            step(2, "ACTIVE", "tool", json!({"tool_name": "run_command", "tool_info": {"parameters": {"CommandLine": "sleep 25"}}})),
            json!({"event": "result", "result": {"status": "ERROR", "error": "interrupted", "finished_reason": "interrupted"}}),
        ]));
        assert_eq!(said.len(), 1, "only the step: {said:?}");
    }

    #[test]
    fn skips_garbage_bad_conversations_and_oversized_lines() {
        let mut reader = Reader::default();
        let mut output =
            b"warning: something\n{\"event\":\"init\",\"conversation_id\":\"bad id!\"}\n".to_vec();
        output.extend(vec![b'x'; super::super::super::lines::MAX_LINE + 1]);
        output.push(b'\n');
        output.extend(lines(&[
            json!({"event": "result", "result": {"status": "SUCCESS", "response": "ok"}}),
        ]));
        assert_eq!(
            reader.push(&output),
            [Said::Finished {
                text: "ok".into(),
                is_error: false
            }]
        );
    }
}
