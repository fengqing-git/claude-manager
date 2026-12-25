//! What one record shows and says, by the decisions of the guest's `history.py`: a person's
//! message or a stopped turn from a `user` record, what they said while Claude was working from
//! an `attachment` one, text, thinking and tool calls from an `assistant` one, the results and
//! the background tasks' last words they bring, and the titles Claude Code writes. Everything
//! borrows from the parsed record.

use cm_chat::translate::{
    HOST_JOB_START, HOST_RUN, ended_server_tool, how_it_left, left_with_one, moved_to_task,
    without_paste_marks,
};
use cm_chat_proto::TaskEnd;
use serde_json::Value;

use super::strings::{clean, first_chars, is_plain_name, py_str, py_trim};
use crate::prompt::{PersonMessage, is_truthy, person_message, put_in_message};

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

    /// Whether it is an item of its own; else it only adds to its call.
    pub(crate) fn has_row(&self) -> bool {
        !matches!(self, Draft::TaskEnded(word) if word.ending == Ending::Began)
    }
}

impl<'a> From<PersonMessage<'a>> for Draft<'a> {
    fn from(PersonMessage { text, images }: PersonMessage<'a>) -> Self {
        let text = without_paste_marks(&text).into_owned();
        Self::User { text, images }
    }
}

/// What a background task said when it ended, from the CLI's own notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Notification {
    /// The call that started the task. The CLI does not name one to a server that it moved to
    /// the background: only its answer to the call ties that to the task ([`moved_to`]).
    pub(crate) call: Option<String>,
    /// The CLI's own name for the task.
    pub(crate) task: Option<String>,
    pub(crate) ending: Ending,
    pub(crate) summary: String,
    pub(crate) result: Option<String>,
}

/// What a background task's last word says of its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    /// How it ended, in the CLI's word for it.
    Said(TaskEnd),
    /// A command on the computer, completed to the CLI however it left: its answer tells.
    Answered,
    /// A command on the computer that only began with it.
    Began,
}

impl Notification {
    /// How the task ended, the `command` it ran being known or not; None where it only began.
    pub(crate) fn end(&self, command: Option<&str>) -> Option<TaskEnd> {
        match self.ending {
            Ending::Said(end) => Some(end),
            Ending::Answered => {
                let answer = self.result.as_deref().unwrap_or_default();
                let with_one = command.map_or(TaskEnd::Failed, left_with_one);
                Some(how_it_left(answer, with_one))
            }
            Ending::Began => None,
        }
    }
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
        Some("attachment") => message(record)
            .map(Draft::from)
            .or_else(|| notification(record).map(Draft::TaskEnded))
            .into_iter()
            .collect(),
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
    message(record).map(Draft::from).into_iter().collect()
}

/// The person's message this record holds: a turn's prompt, or one put in among Claude's work.
pub(crate) fn message(record: &Value) -> Option<PersonMessage<'_>> {
    match kind(record)? {
        "attachment" => put_in_message(record),
        _ => person_message(record),
    }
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

/// What the CLI itself told Claude of a background task: in a message of its own when Claude had
/// nothing to do, else put in among what Claude was working on.
fn told_of_task(record: &Value) -> Option<&Value> {
    let (told, words) = match kind(record)? {
        "user" => (record, content(record)?),
        "attachment" => {
            let attachment = record.get("attachment")?;
            (attachment, attachment.get("prompt")?)
        }
        _ => return None,
    };
    let origin = told.get("origin")?.as_object()?;
    (origin.get("kind").and_then(Value::as_str) == Some("task-notification")).then_some(words)
}

/// The background task's last word, when the CLI itself wrote this record to say it.
pub(crate) fn notification(record: &Value) -> Option<Notification> {
    let text = match told_of_task(record)? {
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
    let name = |tag| tagged_word(head, tag).map(|id| first_chars(id, MAX_NAME_CHARS).to_owned());
    let call = name("tool-use-id");
    let summary = between(head, "<summary>", "</summary>", false);
    let result = between(&text, "<result>", "</result>", true);
    let ending = match tagged_word(head, "status")? {
        "failed" => Ending::Said(TaskEnd::Failed),
        "killed" | "stopped" => Ending::Said(TaskEnd::Stopped),
        // The CLI calls one to a server completed once that answered, whatever the answer is.
        _ => match summary.and_then(ended_server_tool) {
            Some(HOST_RUN) => Ending::Answered,
            Some(HOST_JOB_START) => Ending::Began,
            None if call.is_none() => return None,
            _ => Ending::Said(TaskEnd::Done),
        },
    };
    Some(Notification {
        call,
        task: name("task-id"),
        ending,
        summary: summary.map_or_else(String::new, |text| clean(text, MAX_SUMMARY_CHARS)),
        result: result.map(str::to_owned),
    })
}

/// The task a call to a server goes on as, when the result block at `at` is the CLI's word that
/// it waits for the call no longer.
pub(crate) fn moved_to(record: &Value, at: usize) -> Option<&str> {
    let said = match blocks(record).get(at)?.get("content")? {
        Value::String(text) => text,
        Value::Array(parts) => parts.first()?.get("text")?.as_str()?,
        _ => return None,
    };
    moved_to_task(said).filter(|task| task.len() <= MAX_NAME_CHARS)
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
            (found.call.as_deref(), found.end(None)),
            (Some("t1"), Some(TaskEnd::Failed))
        );
        assert_eq!(found.summary, "it <b>failed");
        assert_eq!(found.result.as_deref(), Some("a</result> b "));
        let mut plain = record.clone();
        plain["origin"] = json!(null);
        assert_eq!(notification(&plain), None);
    }

    #[test]
    fn reads_one_put_in_among_claudes_work_only_when_the_cli_says_whose_it_is() {
        let text = "<task-notification>\n<task-id>k1</task-id>\n<status>completed</status>\n\
            <summary>MCP task k1 (host/run) completed.</summary>\n<result>\nexit code 3 · 1.00 s\n\
            </result>\n</task-notification>";
        let record = json!({"type": "attachment", "attachment": {"type": "queued_command",
            "commandMode": "task-notification", "prompt": text,
            "origin": {"kind": "task-notification"}}});
        let found = notification(&record).unwrap();
        assert_eq!((&found.call, found.task.as_deref()), (&None, Some("k1")));
        assert_eq!(found.end(None), Some(TaskEnd::Failed));
        assert_eq!(found.result.as_deref(), Some("\nexit code 3 · 1.00 s\n"));
        for (field, value) in [
            ("origin", json!(null)),
            ("origin", json!({"kind": "human"})),
        ] {
            let mut other = record.clone();
            other["attachment"][field] = value;
            assert_eq!(notification(&other), None);
        }
        let mut outside = record.clone();
        outside["origin"] = outside["attachment"]["origin"].take();
        assert_eq!(notification(&outside), None);
    }

    #[test]
    fn a_call_to_a_server_names_the_task_it_was_moved_to_only_in_the_clis_own_words() {
        let brings = |content: Value| {
            json!({"type": "user", "message": {"content": [
                {"type": "tool_result", "tool_use_id": "t1", "content": content}]}})
        };
        let slow = "MCP tool \"host/run\" is still running after 120s. It was moved to the \
            background as task k1a and keeps running; you'll receive a notification.";
        let freed =
            "MCP tool \"host/run\" was moved to the background as task k2-b. You can go on.";
        for (said, task) in [
            (slow, Some("k1a")),
            (freed, Some("k2-b")),
            (
                "MCP tool \"host/run\" was moved to the background as task ",
                None,
            ),
            (
                "MCP tool \"host/run\" says: it was moved to the background as task k1",
                None,
            ),
            (
                "MCP tool \"host/run\" ended.\nIt was moved to the background as task k1",
                None,
            ),
            (
                "1\tMCP tool \"host/run\" was moved to the background as task k1.",
                None,
            ),
        ] {
            assert_eq!(moved_to(&brings(json!(said)), 0), task, "{said}");
            let parts = json!([{"type": "text", "text": said}]);
            assert_eq!(moved_to(&brings(parts), 0), task, "{said}");
        }
        assert_eq!(moved_to(&brings(json!([])), 0), None);
        assert_eq!(moved_to(&brings(json!(slow)), 1), None);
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
