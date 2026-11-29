//! `codex exec --json`: one event per line (`thread.started`, `item.started`/`item.completed`
//! for commands, file changes, tool calls and messages, `turn.completed`/`turn.failed`,
//! `error`), read for what a task needs. Lines are untrusted and bounded like Claude Code's.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::{Value, json};

use super::super::lines::Lines;
use super::super::stream::{self, MAX_ID, Said, is_session_id};

/// Most items waiting for their end that are tracked.
const MAX_OUTSTANDING: usize = 256;
/// Longest message kept as the report; the stream's line limit bounds it already.
const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
const MAX_COMPLAINT_CHARS: usize = 300;
const MAX_REFUSAL_CHARS: usize = 200;
/// The API's code for a model the caller cannot use, which Codex passes on.
const MODEL_NOT_FOUND: &str = "model_not_found";

/// Codex refusing the model a run asked for, such as `The 'gpt-5.5' model is not supported
/// when using Codex with a ChatGPT account.`
#[derive(Debug, PartialEq, Eq)]
pub(in crate::team) struct Refusal {
    /// The model it named, when it named something that could be one.
    pub(in crate::team) model: Option<String>,
    /// What it said, in one line.
    pub(in crate::team) reason: String,
}

/// What Codex said a turn failed with, read as a refusal of its model: the API's error as
/// JSON (`{"type":"error","status":400,"error":{"message":…,"code":"model_not_found"}}`),
/// or text naming that code.
pub(in crate::team) fn refusal(said: &str) -> Option<Refusal> {
    let parsed = said
        .find('{')
        .and_then(|at| serde_json::from_str::<Value>(said[at..].trim()).ok());
    let reason = match &parsed {
        Some(value) => {
            let error = value.get("error").unwrap_or(value);
            if error.get("code").and_then(Value::as_str) != Some(MODEL_NOT_FOUND) {
                return None;
            }
            error.get("message").and_then(Value::as_str).unwrap_or(said)
        }
        None if said.contains(MODEL_NOT_FOUND) => said,
        None => return None,
    };
    let reason = stream::clean(reason.trim(), MAX_REFUSAL_CHARS);
    Some(Refusal {
        model: named_model(&reason),
        reason,
    })
}

/// The first `'name'` or `` `name` `` in `text` that could be a model.
fn named_model(text: &str) -> Option<String> {
    ['\'', '`'].into_iter().find_map(|quote| {
        let marks: Vec<usize> = text.match_indices(quote).map(|(at, _)| at).collect();
        marks
            .windows(2)
            .find_map(|pair| super::super::limits::model(&text[pair[0] + 1..pair[1]]).ok())
    })
}

#[derive(Debug, Default)]
pub(in crate::team) struct Reader {
    lines: Lines,
    outstanding: HashSet<String>,
    /// The latest message: the report once the turn completes.
    message: Option<String>,
    /// Nothing started or ended after the latest message: it was the turn's last word.
    is_message_last: bool,
    /// The latest error Codex reported, to tell why it ended.
    complaint: Option<String>,
    /// What the transcript gets of the lines read so far.
    items: crate::team::live::codex::Items,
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
            Event::ThreadStarted { thread_id } => Some(Said::Started {
                session: thread_id.filter(|id| is_session_id(id))?,
                model: None,
            }),
            Event::ItemStarted { item } => {
                self.is_message_last = false;
                let step = step(&item)?;
                if let Some(id) = item.id.filter(|id| id.len() <= MAX_ID)
                    && self.outstanding.len() < MAX_OUTSTANDING
                {
                    self.outstanding.insert(id);
                }
                Some(step)
            }
            Event::ItemCompleted { item } => {
                let was_started = item
                    .id
                    .as_ref()
                    .is_some_and(|id| self.outstanding.remove(id));
                if item.kind.as_deref() == Some("agent_message") {
                    if let Some(text) = item.text.filter(|text| text.len() <= MAX_MESSAGE_BYTES) {
                        self.message = Some(text);
                        self.is_message_last = true;
                    }
                    return None;
                }
                self.is_message_last = false;
                // File changes often arrive only once they are done.
                (!was_started).then(|| step(&item)).flatten()
            }
            Event::TurnCompleted => Some(Said::Finished {
                text: self.message.take().unwrap_or_default(),
                is_error: false,
            }),
            Event::TurnFailed { error } => {
                let text = error.and_then(|error| error.message).unwrap_or_default();
                self.complaint = Some(stream::clean(&text, MAX_COMPLAINT_CHARS));
                // It wrote its last word, then the connection broke before the turn could end:
                // that word is the report.
                if self.is_message_last
                    && is_dropped(&text)
                    && let Some(report) = self.message.take()
                {
                    return Some(Said::Finished {
                        text: report,
                        is_error: false,
                    });
                }
                Some(Said::Finished {
                    text,
                    is_error: true,
                })
            }
            Event::Error { message } => {
                self.complaint = message.map(|text| stream::clean(&text, MAX_COMPLAINT_CHARS));
                None
            }
            Event::Other => None,
        }
    }
}

/// A turn that failed because the connection did, not because of what was asked.
fn is_dropped(said: &str) -> bool {
    let said = said.to_lowercase();
    [
        "stream disconnected",
        "network",
        "connection",
        "error sending request",
        "timed out",
        "timeout",
        "reconnect",
        "econnreset",
    ]
    .iter()
    .any(|phrase| said.contains(phrase))
}

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Event {
    #[serde(rename = "thread.started")]
    ThreadStarted { thread_id: Option<String> },
    #[serde(rename = "item.started")]
    ItemStarted { item: Item },
    #[serde(rename = "item.completed")]
    ItemCompleted { item: Item },
    #[serde(rename = "turn.completed")]
    TurnCompleted,
    #[serde(rename = "turn.failed")]
    TurnFailed { error: Option<Failure> },
    #[serde(rename = "error")]
    Error { message: Option<String> },
    #[serde(other)]
    Other,
}

#[derive(Deserialize)]
struct Failure {
    message: Option<String>,
}

#[derive(Deserialize)]
struct Item {
    id: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
    command: Option<String>,
    #[serde(default)]
    changes: Vec<Change>,
    server: Option<String>,
    tool: Option<String>,
    query: Option<String>,
}

#[derive(Deserialize)]
struct Change {
    path: Option<String>,
}

/// The step an item is, named as Claude Code names its tools so both read alike.
fn step(item: &Item) -> Option<Said> {
    match item.kind.as_deref()? {
        "command_execution" => {
            let command = command_shown(item.command.as_deref().unwrap_or_default());
            Some(stream::tool_use("Bash", &json!({"command": command})))
        }
        "file_change" => {
            let paths: Vec<&str> = item
                .changes
                .iter()
                .filter_map(|change| change.path.as_deref())
                .collect();
            let first = paths.first().copied().unwrap_or_default();
            let mut said = stream::tool_use("Edit", &json!({"file_path": first}));
            if let Said::ToolUse { step, .. } = &mut said
                && paths.len() > 1
            {
                step.push_str(&format!(" (+{})", paths.len() - 1));
            }
            Some(said)
        }
        "mcp_tool_call" => {
            let name = format!(
                "mcp__{}__{}",
                item.server.as_deref().unwrap_or("server"),
                item.tool.as_deref().unwrap_or("tool")
            );
            Some(stream::tool_use(&name, &Value::Null))
        }
        "web_search" => Some(stream::tool_use(
            "WebSearch",
            &json!({"query": item.query.as_deref().unwrap_or_default()}),
        )),
        _ => None,
    }
}

/// `/bin/zsh -lc "cargo test"` as `cargo test`, in one line.
fn command_shown(command: &str) -> String {
    stream::first_line(unwrapped(command))
}

/// The command without the shell Codex wraps each one in.
pub(in crate::team) fn unwrapped(command: &str) -> &str {
    let command = command.trim();
    let inner = ["bash", "zsh", "sh"]
        .into_iter()
        .flat_map(|shell| [format!("{shell} -lc "), format!("{shell} -c ")])
        .find_map(|wrapper| {
            let at = command.find(&wrapper)?;
            // Only a leading shell, such as `/bin/zsh`, not one inside the command.
            (!command[..at].contains(' ')).then(|| &command[at + wrapper.len()..])
        })
        .unwrap_or(command);
    ['"', '\'']
        .into_iter()
        .find_map(|quote| {
            inner
                .strip_prefix(quote)
                .and_then(|rest| rest.strip_suffix(quote))
        })
        .unwrap_or(inner)
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
