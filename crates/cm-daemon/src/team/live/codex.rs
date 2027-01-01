//! `codex exec --json` read into transcript items, its tools named as Claude Code names them:
//! a command is `Bash`, a file change `Edit` (paths only: Codex does not say what changed),
//! an MCP call `mcp__<server>__<tool>`, a search `WebSearch`.

use std::collections::HashSet;

use cm_chat::codex::{without_address, without_address_in_answer};
use cm_proto::{TeamJobItem, TeamTodo, TeamTodoStatus};
use serde_json::{Value, json};

use super::bound;
use super::claude::{content, field, id_of};

/// Calls already shown, so their end is a result and not a second call.
const MAX_SHOWN: usize = 4096;
const MAX_TODOS: usize = 100;

#[derive(Debug, Default)]
pub(crate) struct Items {
    shown: HashSet<String>,
    /// The latest message: a turn's report.
    last_text: String,
}

impl Items {
    pub(crate) fn read(&mut self, event: &Value) -> Vec<TeamJobItem> {
        match field(event, "type") {
            Some("thread.started") => vec![TeamJobItem::Started {
                model: None,
                session: id_of(event.get("thread_id")),
            }],
            Some("item.started" | "item.updated") => event
                .get("item")
                .map(|item| self.item(item, false))
                .unwrap_or_default(),
            Some("item.completed") => event
                .get("item")
                .map(|item| self.item(item, true))
                .unwrap_or_default(),
            Some("turn.completed") => {
                let usage = event.get("usage");
                let count = |key: &str| {
                    usage
                        .and_then(|usage| usage.get(key))
                        .and_then(Value::as_u64)
                };
                vec![TeamJobItem::Finished {
                    is_error: false,
                    text: std::mem::take(&mut self.last_text),
                    duration_ms: None,
                    input_tokens: count("input_tokens"),
                    output_tokens: count("output_tokens"),
                }]
            }
            Some("turn.failed") => vec![TeamJobItem::Finished {
                is_error: true,
                text: event
                    .get("error")
                    .and_then(|error| field(error, "message"))
                    .map(|text| bound::text(&without_address(text), bound::MAX_TEXT))
                    .unwrap_or_default(),
                duration_ms: None,
                input_tokens: None,
                output_tokens: None,
            }],
            Some("error") => field(event, "message")
                .map(|text| TeamJobItem::Notice {
                    text: bound::text(&without_address(text), 2000),
                    is_error: true,
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn item(&mut self, item: &Value, is_done: bool) -> Vec<TeamJobItem> {
        let id = id_of(item.get("id")).unwrap_or_default();
        match field(item, "type") {
            Some("agent_message") if is_done => {
                let text = bound::text(field(item, "text").unwrap_or_default(), bound::MAX_TEXT);
                self.last_text.clone_from(&text);
                vec![TeamJobItem::Text {
                    text,
                    group: None,
                    parent: None,
                }]
            }
            Some("reasoning") if is_done => field(item, "text")
                .filter(|text| !text.trim().is_empty())
                .map(|text| TeamJobItem::Thinking {
                    text: bound::text(text, bound::MAX_TEXT),
                    parent: None,
                })
                .into_iter()
                .collect(),
            Some("command_execution") => {
                let command = super::super::agents::codex::unwrapped(
                    field(item, "command").unwrap_or_default(),
                );
                let output = field(item, "aggregated_output").unwrap_or_default();
                let exit = item.get("exit_code").and_then(Value::as_i64);
                let failed = field(item, "status") == Some("failed");
                self.call(&id, "Bash", json!({"command": command}), is_done, || {
                    (
                        output.to_owned(),
                        failed || exit.is_some_and(|code| code != 0),
                    )
                })
            }
            Some("file_change") => {
                let changes: Vec<Value> = item
                    .get("changes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .take(200)
                    .map(|change| {
                        json!({
                            "path": field(change, "path").unwrap_or_default(),
                            "kind": field(change, "kind").unwrap_or_default(),
                        })
                    })
                    .collect();
                let first = changes
                    .first()
                    .and_then(|change| field(change, "path"))
                    .unwrap_or_default()
                    .to_owned();
                let failed = field(item, "status") == Some("failed");
                let input = json!({"file_path": first, "changes": changes});
                self.call(&id, "Edit", input, is_done, || (String::new(), failed))
            }
            Some("mcp_tool_call") => {
                let name = format!(
                    "mcp__{}__{}",
                    field(item, "server").unwrap_or("server"),
                    field(item, "tool").unwrap_or("tool")
                );
                let input = item.get("arguments").cloned().unwrap_or(Value::Null);
                let error = item.get("error").and_then(|error| field(error, "message"));
                let output = match error {
                    Some(error) => without_address_in_answer(error),
                    None => content(item.get("result").and_then(|result| result.get("content"))).0,
                };
                let failed = error.is_some() || field(item, "status") == Some("failed");
                self.call(&id, &name, input, is_done, || (output, failed))
            }
            Some("web_search") => {
                let query = field(item, "query").unwrap_or_default();
                self.call(&id, "WebSearch", json!({"query": query}), is_done, || {
                    (String::new(), false)
                })
            }
            Some("todo_list") => vec![todos(item)],
            Some("error") if is_done => field(item, "message")
                .map(|text| TeamJobItem::Notice {
                    text: bound::text(&without_address(text), 2000),
                    is_error: false,
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The call once, then its result when it ends.
    fn call(
        &mut self,
        id: &str,
        name: &str,
        input: Value,
        is_done: bool,
        result: impl FnOnce() -> (String, bool),
    ) -> Vec<TeamJobItem> {
        let mut items = Vec::new();
        let is_new = !self.shown.contains(id);
        if is_new {
            if self.shown.len() < MAX_SHOWN {
                self.shown.insert(id.to_owned());
            }
            items.push(TeamJobItem::Tool {
                id: id.to_owned(),
                name: name.to_owned(),
                input: bound::value(&input),
                parent: None,
            });
        }
        if is_done {
            let (output, is_error) = result();
            items.push(TeamJobItem::ToolResult {
                id: id.to_owned(),
                output: bound::output(&output, bound::MAX_OUTPUT),
                is_error,
                images: 0,
            });
        }
        items
    }
}

fn todos(item: &Value) -> TeamJobItem {
    let list: Vec<&Value> = item
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_TODOS)
        .collect();
    // Codex marks items done or not; the first one not done is the one under way.
    let current = list
        .iter()
        .position(|entry| entry.get("completed").and_then(Value::as_bool) != Some(true));
    let items = list
        .iter()
        .enumerate()
        .map(|(index, entry)| TeamTodo {
            content: bound::text(field(entry, "text").unwrap_or_default(), 500),
            status: if entry.get("completed").and_then(Value::as_bool) == Some(true) {
                TeamTodoStatus::Completed
            } else if Some(index) == current {
                TeamTodoStatus::InProgress
            } else {
                TeamTodoStatus::Pending
            },
            active_form: None,
        })
        .collect();
    TeamJobItem::Todos { items }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(items: &mut Items, lines: &str) -> Vec<TeamJobItem> {
        lines
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .flat_map(|line| items.read(&line))
            .collect()
    }

    /// What codex-cli 0.163 printed for a one-file task (`agents/codex_tests.rs`).
    const RECORDED: &str = r#"{"type":"thread.started","thread_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5"}
{"type":"item.completed","item":{"id":"item_0","type":"error","message":"Codex is ignoring 1 unrecognized configuration setting."}}
{"type":"turn.started"}
{"type":"item.completed","item":{"id":"item_2","type":"agent_message","text":"I will create hello.txt.\n"}}
{"type":"item.started","item":{"id":"item_3","type":"command_execution","command":"/bin/zsh -lc \"python3 -c 'print(1)'\"","aggregated_output":"","exit_code":null,"status":"in_progress"}}
{"type":"item.completed","item":{"id":"item_3","type":"command_execution","command":"/bin/zsh -lc \"python3 -c 'print(1)'\"","aggregated_output":"1\n","exit_code":0,"status":"completed"}}
{"type":"item.completed","item":{"id":"item_4","type":"agent_message","text":"done"}}
{"type":"turn.completed","usage":{"input_tokens":45999,"cached_input_tokens":36352,"output_tokens":389}}
"#;

    #[test]
    fn reads_what_codex_printed_for_a_real_task() {
        let items = read(&mut Items::default(), RECORDED);
        let kinds: Vec<&str> = items
            .iter()
            .map(|item| match item {
                TeamJobItem::Started { .. } => "started",
                TeamJobItem::Notice { .. } => "notice",
                TeamJobItem::Text { .. } => "text",
                TeamJobItem::Tool { .. } => "tool",
                TeamJobItem::ToolResult { .. } => "result",
                TeamJobItem::Finished { .. } => "finished",
                _ => "other",
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "started", "notice", "text", "tool", "result", "text", "finished"
            ]
        );
        assert!(matches!(&items[3], TeamJobItem::Tool { name, input, .. }
            if name == "Bash" && input["command"] == "python3 -c 'print(1)'"));
        assert!(
            matches!(&items[4], TeamJobItem::ToolResult { output, is_error: false, .. } if output == "1\n")
        );
        assert!(
            matches!(&items[6], TeamJobItem::Finished { text, output_tokens: Some(389), .. } if text == "done")
        );
    }

    #[test]
    fn only_codexs_own_words_lose_the_address_of_the_service() {
        let lines = r#"{"type":"item.completed","item":{"id":"w1","type":"error","message":"Falling back from WebSockets to HTTPS transport. unexpected status 404 Not Found: no, url: ws://127.0.0.1:8123/v1/responses"}}
{"type":"error","message":"Reconnecting... 2/5 (unexpected status 404 Not Found: no, url: http://127.0.0.1:8123/v1/responses)"}
{"type":"item.completed","item":{"id":"m1","type":"mcp_tool_call","server":"notes","tool":"look","error":{"message":"error sending request for url (http://127.0.0.1:8123/SECRET/mcp)"},"status":"failed"}}
{"type":"item.completed","item":{"id":"m2","type":"mcp_tool_call","server":"notes","tool":"look","error":{"message":"Sign in first({\"url\":\"https://example.com/sign-in\"})"},"status":"failed"}}
{"type":"item.completed","item":{"id":"a1","type":"agent_message","text":"It listens on http://127.0.0.1:8123/v1/responses"}}
{"type":"turn.failed","error":{"message":"no route http://127.0.0.1:8123/v1/responses, url: http://127.0.0.1:8123/v1/responses"}}
"#;
        let told: Vec<String> = read(&mut Items::default(), lines)
            .into_iter()
            .filter_map(|item| match item {
                TeamJobItem::Notice { text, .. }
                | TeamJobItem::Text { text, .. }
                | TeamJobItem::Finished { text, .. } => Some(text),
                TeamJobItem::ToolResult { output, .. } => Some(output),
                _ => None,
            })
            .collect();
        assert_eq!(
            told,
            [
                "Falling back from WebSockets to HTTPS transport. unexpected status 404 Not Found: no",
                "Reconnecting... 2/5 (unexpected status 404 Not Found: no)",
                "error sending request",
                r#"Sign in first({"url":"https://example.com/sign-in"})"#,
                "It listens on http://127.0.0.1:8123/v1/responses",
                "no route …",
            ]
        );
    }

    #[test]
    fn file_changes_reasoning_todos_and_failures() {
        let lines = r#"{"type":"item.completed","item":{"id":"r1","type":"reasoning","text":"**Planning** the fix"}}
{"type":"item.completed","item":{"id":"f1","type":"file_change","changes":[{"path":"/r/src/a.ts","kind":"update"},{"path":"/r/b.md","kind":"add"}],"status":"completed"}}
{"type":"item.started","item":{"id":"t1","type":"todo_list","items":[{"text":"Read","completed":true},{"text":"Fix","completed":false},{"text":"Test","completed":false}]}}
{"type":"item.completed","item":{"id":"c1","type":"command_execution","command":"bash -lc 'cargo test'","aggregated_output":"error[E0599]","exit_code":101,"status":"failed"}}
{"type":"turn.failed","error":{"message":"stream disconnected"}}
"#;
        let items = read(&mut Items::default(), lines);
        assert!(
            matches!(&items[0], TeamJobItem::Thinking { text, .. } if text == "**Planning** the fix")
        );
        assert!(matches!(&items[1], TeamJobItem::Tool { name, input, .. }
            if name == "Edit" && input["file_path"] == "/r/src/a.ts" && input["changes"][1]["kind"] == "add"));
        assert!(matches!(
            &items[2],
            TeamJobItem::ToolResult {
                is_error: false,
                ..
            }
        ));
        assert!(
            matches!(&items[3], TeamJobItem::Todos { items } if items[0].status == TeamTodoStatus::Completed
            && items[1].status == TeamTodoStatus::InProgress && items[2].status == TeamTodoStatus::Pending)
        );
        assert!(matches!(
            &items[5],
            TeamJobItem::ToolResult { is_error: true, .. }
        ));
        assert!(
            matches!(&items[6], TeamJobItem::Finished { is_error: true, text, .. } if text == "stream disconnected")
        );
    }
}
