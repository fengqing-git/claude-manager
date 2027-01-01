//! What a tool did as a row of the conversation, under the names and with the fields that the
//! viewers draw by, which are Claude's for the same work.

mod command;
mod files;
#[cfg(test)]
mod tests;

use cm_chat_proto::limits::{MAX_TOOL_OUTPUT_BYTES, bound_tool_input, head_and_tail, one_line};
use cm_chat_proto::{ChatItem, ItemBody, Timestamp, ToolCall, ToolCategory, ToolState};
use serde_json::{Value, json};

use super::OWN_SERVERS;
use super::call::{Call, Stage};
use super::{plan, questions, steps};
use crate::conversation::memory::value_bytes;
use crate::translate::{tool_category, tool_target};

/// An item whose place in the log is not known yet.
pub(crate) fn item_of(id: &str, at: Timestamp, body: ItemBody) -> ChatItem {
    ChatItem {
        id: id.to_owned(),
        order: 0,
        at,
        fallback: None,
        body,
    }
}

/// It wrote a file among `agy`'s own, which is none that changed for the person.
pub(crate) fn has_own_file(call: &Call) -> bool {
    let written = call.written.as_ref();
    written.is_some_and(|written| plan::is_own_file(&written.path))
}

/// Calls that leave no row of their own: what comes of them is shown elsewhere.
pub(crate) fn is_quiet(call: &Call) -> bool {
    [questions::TOOL, steps::TOOL].contains(&call.name.as_str())
}

/// The names of the tools of a server that are there from the start.
const EAGER: &str = "mcp_";

/// A tool as the viewers know it, and what it was given in their fields.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Known {
    pub(crate) tool: String,
    pub(crate) input: Value,
}

/// What a row says of a call but for how it went.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Short {
    tool: String,
    input: Value,
    target: Option<String>,
}

impl Short {
    pub(crate) fn of(call: &Call, servers: &[String]) -> Self {
        let Known { tool, input } = known(call, servers);
        let target = tool_target(&input).map(|target| one_line(&target.short));
        Self {
            tool,
            input: bound_tool_input(&input),
            target: target.filter(|target| !target.is_empty()),
        }
    }

    pub(crate) fn bytes(&self) -> usize {
        self.tool.len() + value_bytes(&self.input) + self.target.as_ref().map_or(0, String::len)
    }
}

/// The server and the tool of a call that goes to one. `servers` are the names of those this app
/// gave the conversation.
pub(crate) fn server_tool<'a>(call: &'a Call, servers: &'a [String]) -> Option<(&'a str, &'a str)> {
    if call.name == "call_mcp_tool" {
        return Some((call.arg("ServerName"), call.arg("ToolName")));
    }
    eager(&call.name, servers)
}

/// The tool by the name `agy` has for it: two servers that read the same are not the same.
pub(crate) fn full_name(call: &Call, servers: &[String]) -> String {
    match server_tool(call, servers) {
        Some((server, tool)) => format!("mcp__{server}__{tool}"),
        None => call.name.clone(),
    }
}

pub(crate) fn known(call: &Call, servers: &[String]) -> Known {
    let arg = |key: &str| call.args.get(key).cloned().unwrap_or(Value::Null);
    let (tool, input) = match call.name.as_str() {
        "run_command" => ("Bash", command::input_of(call)),
        "write_file" => ("Write", files::written(call)),
        "edit_file" => ("Edit", files::edited(call)),
        "read_file" => {
            let from = call.args.get("StartLine").and_then(Value::as_u64);
            let to = call.args.get("EndLine").and_then(Value::as_u64);
            let count = to.map(|to| (to + 1).saturating_sub(from.unwrap_or(1)));
            let input = json!({ "file_path": arg("Path"), "offset": from, "limit": count });
            ("Read", input)
        }
        "search_web" => ("WebSearch", json!({ "query": arg("query") })),
        "invoke_subagent" => {
            let input = json!({
                "description": arg("Role"),
                "prompt": arg("Prompt"),
                "subagent_type": arg("TypeName"),
            });
            ("Agent", input)
        }
        name => {
            let tool = server_tool(call, servers).map(|(server, tool)| {
                let server = server.strip_prefix(OWN_SERVERS).unwrap_or(server);
                format!("mcp__{}__{}", one_line(server), one_line(tool))
            });
            let is_wrapped = name == "call_mcp_tool";
            return Known {
                tool: tool.unwrap_or_else(|| one_line(name)),
                input: if is_wrapped {
                    arg("Arguments")
                } else {
                    call.args.clone()
                },
            };
        }
    };
    let input = match input {
        Value::Object(fields) => {
            let given = fields.into_iter().filter(|(_, value)| !value.is_null());
            Value::Object(given.collect())
        }
        input => input,
    };
    Known {
        tool: tool.to_owned(),
        input,
    }
}

/// `mcp_cm_echo` is the tool `echo` of the server `cm`. Whose it is only its name says.
fn eager<'a>(name: &'a str, servers: &'a [String]) -> Option<(&'a str, &'a str)> {
    let rest = name.strip_prefix(EAGER)?;
    let of = |server: &'a String| {
        let tool = rest.strip_prefix(server.as_str())?.strip_prefix('_')?;
        (!tool.is_empty()).then_some((server.as_str(), tool))
    };
    let named = servers.iter().filter_map(of);
    named.max_by_key(|(server, _)| server.len())
}

/// How a call reads that did not end when its turn did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Left {
    /// Its turn runs, or it never had one.
    Running,
    /// It goes on without its turn.
    Behind,
    /// Its turn was stopped, or came to nothing, and it with that.
    Stopped,
}

/// The row of `call`, and its whole output where the row holds only a part of it.
pub(crate) fn row_of(
    call: &Call,
    row: &str,
    servers: &[String],
    left: Left,
) -> (ToolCall, Option<String>) {
    let short = call.short.as_deref().cloned();
    let Short {
        tool,
        input,
        target,
    } = short.unwrap_or_else(|| Short::of(call, servers));
    let is_refused = call.is_refused();
    let state = match (call.stage, left) {
        _ if is_refused => ToolState::Stopped,
        // It never came to anything of its own.
        (Stage::Failed, Left::Stopped) if call.has_no_words() => ToolState::Stopped,
        (Stage::Failed, _) => ToolState::Error,
        (Stage::Completed, _) | (Stage::Open, Left::Behind) => ToolState::Done,
        (Stage::Open, Left::Running) => ToolState::Running,
        (Stage::Open, Left::Stopped) => ToolState::Stopped,
    };
    let category = match tool_category(&tool) {
        ToolCategory::Other if !tool.starts_with("mcp__") => category_of(&call.kind),
        category => category,
    };
    let mut shown = ToolCall {
        call: row.to_owned(),
        name: tool,
        category,
        group: row.to_owned(),
        target,
        state,
        is_blocked: false,
        is_refused,
        file_change: None,
        input: Some(input),
        output: None,
        output_total: None,
        detail: None,
        ended_at: call.ended_at,
        crew: None,
    };
    if !call.is_over() {
        return (shown, None);
    }
    let output = match call.name.as_str() {
        "run_command" => command::end(call, &mut shown),
        "write_file" | "edit_file" if state == ToolState::Done => {
            files::end(call, &mut shown);
            String::new()
        }
        _ => call.words(),
    };
    let kept = head_and_tail(&output, MAX_TOOL_OUTPUT_BYTES);
    shown.output_total = kept.total;
    shown.output = Some(kept.text);
    (shown, kept.total.map(|_| output))
}

/// Of a tool nobody here knows, by the kind `agy` gives it.
fn category_of(kind: &str) -> ToolCategory {
    match kind {
        "read" => ToolCategory::Read,
        "edit" | "delete" | "move" => ToolCategory::Edit,
        "search" => ToolCategory::Search,
        "execute" => ToolCategory::Command,
        "fetch" => ToolCategory::Web,
        _ => ToolCategory::Other,
    }
}
