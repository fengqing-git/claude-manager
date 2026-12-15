//! `cm plugins mcp`: developer mode's tools (`dev_plugin_*`) for Claude Code on this computer,
//! as an MCP server on standard input and output (`claude mcp add cm-plugins -- cm plugins
//! mcp`). Every call goes to the running Claude Manager, which answers it as the person signed
//! in; this never starts it. The tools are always listed: when they can't be used, each call
//! says why in a sentence for Claude. Standard output carries MCP and nothing else.

use std::sync::Arc;

use cm_client::{Client, ConnectOptions};
use cm_proto::dev_tools::{LOCAL_INSTRUCTIONS, LOCAL_TOOLS, local_tool_definitions};
use cm_proto::{DevToolAnswer, DevToolCall, ErrorCode, method};
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, mpsc};

use crate::app::{App, Failure};

/// Newest first; an unknown version gets the newest.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
/// Longest request line, in bytes.
const MAX_LINE: usize = 1024 * 1024;
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const NOT_RUNNING: &str = "Claude Manager is not running on this computer, so its developer \
tools can't be used. The person opens Claude Manager, then Claude can try again.";

pub(crate) async fn serve(app: &App) -> Result<i32, Failure> {
    let daemon = Arc::new(Daemon {
        options: app.options_without_start(),
        client: Mutex::new(None),
    });
    let (replies, mut outgoing) = mpsc::channel::<String>(64);
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(mut line) = outgoing.recv().await {
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let mut input = BufReader::new(tokio::io::stdin());
    let mut line = Vec::new();
    loop {
        let read = match read_line(&mut input, &mut line).await {
            Ok(read) => read,
            Err(error) => {
                eprintln!("cm plugins mcp: could not read standard input: {error}");
                break;
            }
        };
        let reply = match read {
            Line::End => break,
            Line::TooLong => Some(error(
                &Value::Null,
                INVALID_REQUEST,
                "the request is too large",
            )),
            Line::Text if line.iter().all(u8::is_ascii_whitespace) => None,
            Line::Text => handle(&daemon, &replies, &line),
        };
        if let Some(reply) = reply
            && replies.send(reply).await.is_err()
        {
            break;
        }
    }
    drop(replies);
    let _ = writer.await;
    Ok(0)
}

enum Line {
    Text,
    TooLong,
    End,
}

/// Reads the next line into `line`, without its newline; a line over [`MAX_LINE`] is skipped.
async fn read_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    line: &mut Vec<u8>,
) -> std::io::Result<Line> {
    line.clear();
    let mut is_too_long = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(match (is_too_long, line.is_empty()) {
                (true, _) => Line::TooLong,
                (false, true) => Line::End,
                (false, false) => Line::Text,
            });
        }
        let end = available.iter().position(|byte| *byte == b'\n');
        let part = &available[..end.unwrap_or(available.len())];
        if !is_too_long {
            if line.len() + part.len() > MAX_LINE {
                is_too_long = true;
                line.clear();
            } else {
                line.extend_from_slice(part);
            }
        }
        let used = end.map_or(available.len(), |end| end + 1);
        reader.consume(used);
        if end.is_some() {
            return Ok(if is_too_long {
                Line::TooLong
            } else {
                Line::Text
            });
        }
    }
}

/// The reply to one message, or `None` when it needs none or a call answers it later.
fn handle(daemon: &Arc<Daemon>, replies: &mpsc::Sender<String>, message: &[u8]) -> Option<String> {
    let Ok(Value::Object(mut message)) = serde_json::from_slice::<Value>(message) else {
        return Some(error(&Value::Null, PARSE_ERROR, "not a JSON-RPC message"));
    };
    let id = message
        .remove("id")
        .filter(|id| matches!(id, Value::String(_) | Value::Number(_)));
    let params = message.remove("params").unwrap_or(Value::Null);
    let method = match message.remove("method") {
        Some(Value::String(method)) => method,
        // A response: this server never asks anything.
        None if message.contains_key("result") || message.contains_key("error") => return None,
        _ => {
            return Some(error(
                &id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "no method",
            ));
        }
    };
    // Notifications, `notifications/initialized` and `notifications/cancelled` among them.
    let id = id?;
    match method.as_str() {
        "initialize" => {
            let requested = params.get("protocolVersion").and_then(Value::as_str);
            let version = PROTOCOL_VERSIONS
                .iter()
                .find(|known| Some(**known) == requested)
                .unwrap_or(&PROTOCOL_VERSIONS[0]);
            Some(result(
                &id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "cm-plugins", "version": cm_proto::VERSION},
                    "instructions": LOCAL_INSTRUCTIONS,
                }),
            ))
        }
        "ping" => Some(result(&id, json!({}))),
        "tools/list" => Some(result(&id, json!({"tools": local_tool_definitions()}))),
        "tools/call" => {
            let Some(name) = params
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_owned)
            else {
                return Some(error(&id, INVALID_PARAMS, "tools/call needs a tool name"));
            };
            let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
            let daemon = Arc::clone(daemon);
            let replies = replies.clone();
            tokio::spawn(async move {
                let answer = daemon.call(name, arguments).await;
                let _ = replies.send(result(&id, answer.result())).await;
            });
            None
        }
        _ => Some(error(&id, METHOD_NOT_FOUND, "unknown method")),
    }
}

/// The running Claude Manager, reached on the first call and again after it went away.
struct Daemon {
    options: ConnectOptions,
    client: Mutex<Option<Arc<Client>>>,
}

impl Daemon {
    async fn call(&self, name: String, arguments: Value) -> DevToolAnswer {
        if !LOCAL_TOOLS.contains(&name.as_str()) {
            return refusal("not_found", &format!("There is no tool named {name}."));
        }
        let Some(client) = self.client().await else {
            return refusal("not_running", NOT_RUNNING);
        };
        match client
            .call::<method::PluginDevTool>(DevToolCall { name, arguments })
            .await
        {
            Ok(answer) => answer,
            Err(failure) => {
                *self.client.lock().await = None;
                if failure.code == ErrorCode::Disconnected {
                    return refusal("not_running", NOT_RUNNING);
                }
                eprintln!("cm plugins mcp: Claude Manager refused a call: {failure}");
                refusal(
                    "unavailable",
                    &format!(
                        "Claude Manager could not answer: {}. If it was just updated, the \
                         person opens it once, then Claude can try again.",
                        failure.message
                    ),
                )
            }
        }
    }

    async fn client(&self) -> Option<Arc<Client>> {
        let mut client = self.client.lock().await;
        if client.is_none() {
            match Client::connect(&self.options).await {
                Ok(connected) => *client = Some(Arc::new(connected)),
                Err(failure) => {
                    eprintln!("cm plugins mcp: could not reach Claude Manager: {failure}");
                }
            }
        }
        client.clone()
    }
}

fn refusal(code: &str, message: &str) -> DevToolAnswer {
    DevToolAnswer {
        data: json!({"error": {"code": code, "message": message, "params": {}}}),
        is_error: true,
    }
}

fn result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn lines(input: &[u8]) -> Vec<Option<String>> {
        let mut reader = BufReader::with_capacity(16, input);
        let mut line = Vec::new();
        let mut read = Vec::new();
        loop {
            match read_line(&mut reader, &mut line).await.unwrap() {
                Line::End => return read,
                Line::TooLong => read.push(None),
                Line::Text => read.push(Some(String::from_utf8(line.clone()).unwrap())),
            }
        }
    }

    #[tokio::test]
    async fn lines_are_read_whole_and_long_ones_skipped() {
        let long = "x".repeat(MAX_LINE + 1);
        let input = format!("{{\"a\":1}}\n{long}\nlast");
        assert_eq!(
            lines(input.as_bytes()).await,
            [Some("{\"a\":1}".to_owned()), None, Some("last".to_owned())]
        );
    }

    #[tokio::test]
    async fn answers_without_claude_manager() {
        let daemon = Arc::new(Daemon {
            options: ConnectOptions::existing(
                cm_proto::ClientKind::Cli,
                std::env::temp_dir().join("cm-plugins-mcp-no-daemon.sock"),
            ),
            client: Mutex::new(None),
        });
        let (replies, _outgoing) = mpsc::channel(4);
        let listed = handle(
            &daemon,
            &replies,
            br#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        )
        .unwrap();
        let listed: Value = serde_json::from_str(&listed).unwrap();
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 6);
        let answer = daemon.call("dev_plugin_logs".to_owned(), json!({})).await;
        assert!(answer.is_error);
        assert_eq!(answer.data["error"]["message"], NOT_RUNNING);
        let unknown = daemon.call("plugin_submit".to_owned(), json!({})).await;
        assert_eq!(unknown.data["error"]["code"], "not_found");
        assert_eq!(
            handle(
                &daemon,
                &replies,
                br#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#
            ),
            None
        );
    }
}
