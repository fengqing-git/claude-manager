//! What one record shows and says, by the decisions of the guest's `history.py`: a person's
//! message or a stopped turn from a `user` record, text, thinking and tool calls from an
//! `assistant` one, the results and the background tasks' last words they bring, and the
//! titles Claude Code writes. Everything borrows from the parsed record.

use serde_json::Value;

use super::strings::{clean, first_chars, is_plain_name, py_str, py_trim};
use crate::prompt::{is_truthy, person_message};

/// Tools whose call starts a subagent.
pub(crate) const AGENT_TOOLS: [&str; 2] = ["Agent", "Task"];
/// Tools whose finished call moves into or out of a worktree, shown as that move.
pub(crate) const WORKTREE_TOOLS: [&str; 2] = ["EnterWorktree", "ExitWorktree"];
const STOPPED: [&str; 2] = [
    "[Request interrupted by user]",
    "[Request interrupted by user for tool use]",
];
/// The model Claude Code names on a reply it made up itself.
pub(crate) const SYNTHETIC_MODEL: &str = "<synthetic>";
pub(crate) const MAX_NAME_CHARS: usize = 100;
const MAX_STATUS_CHARS: usize = 40;
const MAX_SUMMARY_CHARS: usize = 2000;
const MAX_AGENT_ID: usize = 64;

/// One item a record shows, before it is made a contract item.
#[derive(Debug)]
pub(crate) enum Draft<'a> {
    User {
        text: String,
        images: Vec<&'a Value>,
    },
    Stopped,
    Text(&'a str),
    Thinking(&'a str),
    Tool {
        call: String,
        name: &'a str,
        input: Option<&'a Value>,
    },
    /// A background task's last word. `history.py` only adds it to the call; the contract has
    /// a row for it, which a live conversation shows where the word came, so it is shown there.
    TaskEnded(Notification),
}

impl Draft<'_> {
    /// Whether it is a call that a run of calls in a row takes in.
    pub(crate) fn is_call(&self) -> bool {
        matches!(self, Draft::Tool { name, .. } if !WORKTREE_TOOLS.contains(name))
    }
}

/// What a background task said when it ended, from the CLI's own notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notification {
    pub(crate) call: String,
    pub(crate) status: String,
    pub(crate) summary: String,
    pub(crate) result: Option<String>,
}

pub(crate) fn flag(record: &Value, name: &str) -> bool {
    record.get(name).is_some_and(is_truthy)
}

pub(crate) fn kind(record: &Value) -> Option<&str> {
    record.get("type").and_then(Value::as_str)
}

fn content(record: &Value) -> Option<&Value> {
    record
        .get("message")
        .and_then(Value::as_object)
        .and_then(|message| message.get("content"))
}

fn blocks(record: &Value) -> &[Value] {
    match content(record) {
        Some(Value::Array(blocks)) => blocks,
        _ => &[],
    }
}

fn block_kind(block: &Value) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

/// The items a record shows, in order. Sidechains are the caller's to leave out.
pub(crate) fn drafts(record: &Value) -> Vec<Draft<'_>> {
    match kind(record) {
        Some("user") => {
            let mut drafts = user_drafts(record);
            drafts.extend(notification(record).map(Draft::TaskEnded));
            drafts
        }
        Some("assistant") => assistant_drafts(record),
        _ => Vec::new(),
    }
}

fn is_stopped(text: &str) -> bool {
    STOPPED.contains(&py_trim(text))
}

fn user_drafts(record: &Value) -> Vec<Draft<'_>> {
    if !flag(record, "isSidechain") && !flag(record, "isMeta") {
        let is_stop = match content(record) {
            Some(Value::String(text)) => is_stopped(text),
            Some(Value::Array(blocks)) => blocks.iter().any(|block| {
                block_kind(block) == Some("text")
                    && block
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(is_stopped)
            }),
            _ => false,
        };
        if is_stop {
            return vec![Draft::Stopped];
        }
    }
    person_message(record)
        .map(|message| Draft::User {
            text: message.text,
            images: message.images,
        })
        .into_iter()
        .collect()
}

/// Whether Claude Code wrote the reply itself rather than a model: an API error, or the
/// placeholder it adds when it takes up a session whose last word was the person's. Neither is
/// Claude's answer.
fn is_made_up(record: &Value) -> bool {
    flag(record, "isApiErrorMessage")
        || record
            .get("message")
            .and_then(|message| message.get("model"))
            .and_then(Value::as_str)
            == Some(SYNTHETIC_MODEL)
}

fn assistant_drafts(record: &Value) -> Vec<Draft<'_>> {
    if is_made_up(record) {
        return Vec::new();
    }
    fn said<'a>(block: &'a Value, field: &str) -> Option<&'a str> {
        block
            .get(field)
            .and_then(Value::as_str)
            .filter(|text| !py_trim(text).is_empty())
    }
    blocks(record)
        .iter()
        .filter_map(|block| match block_kind(block)? {
            "text" => said(block, "text").map(Draft::Text),
            "thinking" => said(block, "thinking").map(Draft::Thinking),
            "tool_use" => {
                let name = block.get("name")?.as_str()?;
                let call = block
                    .get("id")
                    .map_or_else(String::new, |id| py_str(Some(id)));
                Some(Draft::Tool {
                    call: first_chars(&call, MAX_NAME_CHARS).to_owned(),
                    name: first_chars(name, MAX_NAME_CHARS),
                    input: block.get("input"),
                })
            }
            _ => None,
        })
        .collect()
}

/// The calls whose results a `user` record brings: each block's place and its call.
pub(crate) fn tool_results(record: &Value) -> Vec<(usize, String)> {
    if kind(record) != Some("user") {
        return Vec::new();
    }
    blocks(record)
        .iter()
        .enumerate()
        .filter(|(_, block)| block.is_object() && block_kind(block) == Some("tool_result"))
        .map(|(at, block)| {
            let call = py_str(block.get("tool_use_id"));
            (at, first_chars(&call, MAX_NAME_CHARS).to_owned())
        })
        .collect()
}

/// The result block at `at` of a record: whether it failed, and what it gave back whole up to
/// `limit` characters. A subagent that handed back gives its report instead.
pub(crate) fn tool_result(record: &Value, at: usize, limit: usize) -> Option<(bool, String)> {
    let block = blocks(record).get(at)?;
    let is_error = block.get("is_error") == Some(&Value::Bool(true));
    let output = handed_back(record, limit).unwrap_or_else(|| tool_output(block, limit));
    Some((is_error, output))
}

fn tool_output(block: &Value, limit: usize) -> String {
    match block.get("content") {
        Some(Value::String(text)) => clean(text, limit),
        Some(Value::Array(parts)) => {
            let texts: Vec<&str> = parts
                .iter()
                .filter(|part| part.is_object())
                .filter_map(|part| part.get("text").and_then(Value::as_str))
                .collect();
            clean(&texts.join("\n"), limit)
        }
        _ => String::new(),
    }
}

fn handed_back(record: &Value, limit: usize) -> Option<String> {
    let result = record.get("toolUseResult")?.as_object()?;
    if !result.contains_key("handback") {
        return None;
    }
    let text = result
        .get("handbackReport")
        .and_then(Value::as_object)
        .and_then(|report| report.get("text"))
        .and_then(Value::as_str);
    Some(text.map_or_else(String::new, |text| clean(text, limit)))
}

/// The subagent an Agent call's result names, when its id is safe to look up.
pub(crate) fn started_agent(record: &Value) -> Option<&str> {
    let agent = record.get("toolUseResult")?.get("agentId")?.as_str()?;
    is_plain_name(agent, MAX_AGENT_ID).then_some(agent)
}

/// The background task's last word, when the CLI itself wrote this record to say it.
pub(crate) fn notification(record: &Value) -> Option<Notification> {
    let origin = record.get("origin")?.as_object()?;
    if origin.get("kind").and_then(Value::as_str) != Some("task-notification") {
        return None;
    }
    let text = match content(record)? {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block_kind(block) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => return None,
    };
    let head = text.split("<result>").next().unwrap_or_default();
    let call = tagged_word(head, "tool-use-id")?;
    let status = tagged_word(head, "status")?;
    let summary = between(head, "<summary>", "</summary>", false);
    let result = between(&text, "<result>", "</result>", true);
    Some(Notification {
        call: first_chars(call, MAX_NAME_CHARS).to_owned(),
        status: first_chars(status, MAX_STATUS_CHARS).to_owned(),
        summary: summary.map_or_else(String::new, |text| clean(text, MAX_SUMMARY_CHARS)),
        result: result.map(str::to_owned),
    })
}

/// `<tag>([^<]+)</tag>`, the first that matches.
fn tagged_word<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    text.match_indices(&open).find_map(|(at, _)| {
        let rest = &text[at + open.len()..];
        let word = &rest[..rest.find('<').unwrap_or(rest.len())];
        (!word.is_empty() && rest[word.len()..].starts_with(&close)).then_some(word)
    })
}

/// What lies between the first `open` and the first (or, `is_greedy`, the last) `close` after it.
fn between<'a>(text: &'a str, open: &str, close: &str, is_greedy: bool) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let rest = &text[start..];
    let end = if is_greedy {
        rest.rfind(close)?
    } else {
        rest.find(close)?
    };
    Some(&rest[..end])
}

/// Which of Claude Code's titles a record holds, and the title when it is not blank.
pub(crate) fn title(record: &Value) -> Option<(TitleKind, &str)> {
    let (kind, field) = match kind(record)? {
        "custom-title" => (TitleKind::Custom, "customTitle"),
        "ai-title" => (TitleKind::Ai, "aiTitle"),
        "summary" => (TitleKind::Summary, "summary"),
        _ => return None,
    };
    let value = record.get(field)?.as_str()?;
    (!py_trim(value).is_empty()).then_some((kind, value))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TitleKind {
    Custom,
    Ai,
    Summary,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn reads_a_notification_as_history_py_does() {
        let text = "<task-notification><tool-use-id>t1</tool-use-id><status>failed</status>\
            <summary>it <b>failed</summary><result>a</result> b </result></task-notification>";
        let record = json!({"type": "user", "origin": {"kind": "task-notification"},
            "message": {"content": [{"type": "text", "text": text}]}});
        let found = notification(&record).unwrap();
        assert_eq!(
            (found.call.as_str(), found.status.as_str()),
            ("t1", "failed")
        );
        assert_eq!(found.summary, "it <b>failed");
        assert_eq!(found.result.as_deref(), Some("a</result> b "));
        let mut plain = record.clone();
        plain["origin"] = json!(null);
        assert_eq!(notification(&plain), None);
    }

    #[test]
    fn a_tagged_word_is_the_first_that_matches() {
        assert_eq!(tagged_word("<s></s><s>x</s>", "s"), Some("x"));
        assert_eq!(tagged_word("<s>x<y</s>", "s"), None);
    }

    #[test]
    fn a_tool_call_without_an_id_has_an_empty_one() {
        let record = json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "name": "Read"},
            {"type": "tool_use", "id": null, "name": "Read"},
            {"type": "text", "text": " \u{1f} "},
        ]}});
        let calls: Vec<String> = drafts(&record)
            .into_iter()
            .filter_map(|draft| match draft {
                Draft::Tool { call, .. } => Some(call),
                _ => None,
            })
            .collect();
        assert_eq!(calls, ["", "None"]);
    }
}
