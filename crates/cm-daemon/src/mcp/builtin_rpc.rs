//! The MCP servers the daemon answers itself (`crew`, `task`, `ssh`), over the connection an account's
//! hub handed over: newline-delimited JSON-RPC 2.0 with the methods a tools server needs.
//! Each `tools/call` runs on its own task, so slow tools never hold up the others. A server whose
//! tools change while it runs (a plugin's) says so with `notifications/tools/list_changed`.

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use super::{GuestPipe, ToGuest};

/// Newest first; an unknown version gets the newest.
const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_BAD_LINES: u32 = 64;
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
const BUSY: i64 = -32000;

/// What sets one server apart from another.
pub(crate) struct Settings {
    /// `serverInfo.name`.
    pub(crate) name: &'static str,
    /// Left out of `initialize` when empty.
    pub(crate) instructions: &'static str,
    /// Longest request line, in bytes.
    pub(crate) max_line: usize,
    /// Tool calls one connection may have running at once.
    pub(crate) max_calls: usize,
    /// The refusal past `max_calls`.
    pub(crate) busy: &'static str,
}

/// The tools of one connection.
#[async_trait]
pub(crate) trait Tools: Send + Sync + 'static {
    fn definitions(&self) -> Value;

    /// The `result` of a `tools/call`: `{"content": […], "isError": …}`. Dropped when the
    /// client cancels the call or the connection ends.
    async fn call(&self, name: String, arguments: Value) -> Value;
}

/// A tool's answer: one JSON object in a text block.
pub(crate) fn answer(outcome: Result<Value, String>) -> Value {
    let (body, is_error) = match outcome {
        Ok(body) => (body, false),
        Err(error) => (json!({"error": error}), true),
    };
    json!({
        "content": [{"type": "text", "text": body.to_string()}],
        "isError": is_error,
    })
}

/// Serves one connection until it ends or `cancel` fires; running calls end with it.
pub(crate) async fn serve(
    settings: &Settings,
    tools: Arc<dyn Tools>,
    pipe: GuestPipe,
    cancel: CancellationToken,
) {
    serve_changing(settings, tools, pipe, cancel, None).await;
}

/// [`serve`] for tools that change: each move of `changes` after the client listed them tells it
/// to list them again.
pub(crate) async fn serve_changing(
    settings: &Settings,
    tools: Arc<dyn Tools>,
    pipe: GuestPipe,
    cancel: CancellationToken,
    mut changes: Option<watch::Receiver<u64>>,
) {
    let is_changing = changes.is_some();
    let mut is_listed = false;
    let GuestPipe { input, mut output } = pipe;
    let (answers, mut answered) = mpsc::channel::<(String, String)>(settings.max_calls * 2);
    let mut calls: HashMap<String, AbortHandle> = HashMap::new();
    let mut line = Vec::new();
    let mut is_skipping = false;
    let mut bad_lines = 0;
    loop {
        tokio::select! {
            () = cancel.cancelled() => break,
            chunk = output.recv() => {
                let Some(chunk) = chunk else { break };
                for part in chunk.split_inclusive(|byte| *byte == b'\n') {
                    let (text, is_end) = match part.strip_suffix(b"\n") {
                        Some(text) => (text, true),
                        None => (part, false),
                    };
                    if !is_skipping {
                        if line.len() + text.len() > settings.max_line {
                            line.clear();
                            is_skipping = true;
                        } else {
                            line.extend_from_slice(text);
                        }
                    }
                    if !is_end {
                        continue;
                    }
                    if is_skipping {
                        is_skipping = false;
                        bad_lines += 1;
                        let _ = send(&input, error(&Value::Null, INVALID_REQUEST, "the request is too large")).await;
                        continue;
                    }
                    let message = std::mem::take(&mut line);
                    if message.iter().all(u8::is_ascii_whitespace) {
                        continue;
                    }
                    let mut connection = Connection { settings, tools: &tools, answers: &answers, calls: &mut calls, is_changing, is_listed: &mut is_listed };
                    if let Some(reply) = connection.handle(&message) {
                        if reply.is_error { bad_lines += 1; }
                        if !send(&input, reply.text).await { break; }
                    }
                }
                if bad_lines > MAX_BAD_LINES {
                    tracing::info!(server = settings.name, "closed an MCP connection that sent too many unreadable lines");
                    break;
                }
            }
            Some((key, answer)) = answered.recv() => {
                calls.remove(&key);
                if !send(&input, answer).await { break; }
            }
            is_changed = changed(&mut changes) => {
                if is_changed && is_listed && !send(&input, LIST_CHANGED.to_owned()).await {
                    break;
                }
            }
        }
    }
    for call in calls.into_values() {
        call.abort();
    }
}

const LIST_CHANGED: &str = r#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#;

/// Whether `changes` moved; never, without one or once its sender is gone.
async fn changed(changes: &mut Option<watch::Receiver<u64>>) -> bool {
    let Some(receiver) = changes else {
        return std::future::pending().await;
    };
    if receiver.changed().await.is_ok() {
        return true;
    }
    *changes = None;
    false
}

struct Reply {
    text: String,
    is_error: bool,
}

struct Connection<'a> {
    settings: &'a Settings,
    tools: &'a Arc<dyn Tools>,
    answers: &'a mpsc::Sender<(String, String)>,
    calls: &'a mut HashMap<String, AbortHandle>,
    is_changing: bool,
    is_listed: &'a mut bool,
}

impl Connection<'_> {
    fn handle(&mut self, message: &[u8]) -> Option<Reply> {
        let failed = |id: &Value, code, text| {
            Some(Reply {
                text: error(id, code, text),
                is_error: true,
            })
        };
        let Ok(Value::Object(mut object)) = serde_json::from_slice::<Value>(message) else {
            return failed(&Value::Null, PARSE_ERROR, "not a JSON-RPC message");
        };
        let id = object
            .remove("id")
            .filter(|id| matches!(id, Value::String(_) | Value::Number(_)));
        let params = object.remove("params").unwrap_or(Value::Null);
        let method = match object.remove("method") {
            Some(Value::String(method)) => method,
            // A response: the server never asks anything, so there is nothing to match.
            None if object.contains_key("result") || object.contains_key("error") => return None,
            _ => return failed(&id.unwrap_or(Value::Null), INVALID_REQUEST, "no method"),
        };
        let Some(id) = id else {
            if method == "notifications/cancelled"
                && let Some(request) = params.get("requestId")
                && let Some(call) = self.calls.remove(&request.to_string())
            {
                call.abort();
            }
            return None;
        };
        let answer = match method.as_str() {
            "initialize" => {
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = PROTOCOL_VERSIONS
                    .iter()
                    .find(|known| Some(**known) == requested)
                    .unwrap_or(&PROTOCOL_VERSIONS[0]);
                let mut answer = json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": self.is_changing}},
                    "serverInfo": {"name": self.settings.name, "version": cm_proto::VERSION},
                });
                if !self.settings.instructions.is_empty() {
                    answer["instructions"] = json!(self.settings.instructions);
                }
                result(&id, answer)
            }
            "ping" => result(&id, json!({})),
            "tools/list" => {
                *self.is_listed = true;
                result(&id, json!({"tools": self.tools.definitions()}))
            }
            "tools/call" => return self.call(id, &params),
            _ => return failed(&id, METHOD_NOT_FOUND, "unknown method"),
        };
        Some(Reply {
            text: answer,
            is_error: false,
        })
    }

    fn call(&mut self, id: Value, params: &Value) -> Option<Reply> {
        let failed = |code, text| {
            Some(Reply {
                text: error(&id, code, text),
                is_error: true,
            })
        };
        let Some(name) = params
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return failed(INVALID_PARAMS, "tools/call needs a tool name");
        };
        let key = id.to_string();
        if self.calls.contains_key(&key) {
            return failed(INVALID_REQUEST, "a call with this id is still running");
        }
        if self.calls.len() >= self.settings.max_calls {
            return failed(BUSY, self.settings.busy);
        }
        let arguments = params.get("arguments").cloned().unwrap_or(Value::Null);
        let tools = Arc::clone(self.tools);
        let answers = self.answers.clone();
        let task_key = key.clone();
        let task = tokio::spawn(async move {
            let answer = tools.call(name, arguments).await;
            let _ = answers.send((task_key, result(&id, answer))).await;
        });
        self.calls.insert(key, task.abort_handle());
        None
    }
}

async fn send(input: &mpsc::Sender<ToGuest>, mut text: String) -> bool {
    text.push('\n');
    input.send(ToGuest::Data(Bytes::from(text))).await.is_ok()
}

fn result(id: &Value, result: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()
}

fn error(id: &Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::super::pipe::testing::{self, Program};
    use super::*;

    /// Echoes its arguments; `slow` waits until cancelled.
    struct Echo;

    #[async_trait]
    impl Tools for Echo {
        fn definitions(&self) -> Value {
            json!([{"name": "echo"}])
        }

        async fn call(&self, name: String, arguments: Value) -> Value {
            if name == "slow" {
                std::future::pending::<()>().await;
            }
            answer(Ok(json!({"tool": name, "arguments": arguments})))
        }
    }

    const SETTINGS: Settings = Settings {
        name: "cm-test",
        instructions: "test",
        max_line: 1024,
        max_calls: 2,
        busy: "too many calls",
    };

    fn start() -> (Program, CancellationToken, tokio::task::JoinHandle<()>) {
        let (pipe, program) = testing::pipe();
        let cancel = CancellationToken::new();
        let serving = tokio::spawn({
            let cancel = cancel.clone();
            async move { serve(&SETTINGS, Arc::new(Echo), pipe, cancel).await }
        });
        (program, cancel, serving)
    }

    async fn write(program: &Program, text: &str) {
        program
            .writes
            .send(Bytes::from(format!("{text}\n")))
            .await
            .unwrap();
    }

    async fn read(program: &mut Program) -> Value {
        let message = tokio::time::timeout(Duration::from_secs(5), program.reads.recv())
            .await
            .expect("an answer in time");
        let Some(ToGuest::Data(bytes)) = message else {
            panic!("expected an answer");
        };
        serde_json::from_slice(&bytes).unwrap()
    }

    #[tokio::test]
    async fn negotiates_the_version_and_lists_the_tools() {
        let (mut program, cancel, _serving) = start();
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#,
        )
        .await;
        let answer = read(&mut program).await;
        assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(answer["result"]["serverInfo"]["name"], "cm-test");
        assert_eq!(
            answer["result"]["capabilities"]["tools"]["listChanged"],
            false
        );
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":"x","method":"initialize","params":{"protocolVersion":"1999"}}"#,
        )
        .await;
        assert_eq!(
            read(&mut program).await["result"]["protocolVersion"],
            PROTOCOL_VERSIONS[0]
        );
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        )
        .await;
        assert_eq!(
            read(&mut program).await["result"]["tools"][0]["name"],
            "echo"
        );
        write(&program, r#"{"jsonrpc":"2.0","id":3,"method":"ping"}"#).await;
        assert_eq!(read(&mut program).await["result"], json!({}));
        cancel.cancel();
    }

    #[tokio::test]
    async fn calls_tools_and_refuses_what_is_not_json_rpc() {
        let (mut program, cancel, _serving) = start();
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"echo","arguments":{"a":1}}}"#,
        )
        .await;
        let answer = read(&mut program).await;
        assert_eq!(answer["id"], 5);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            json!({"tool": "echo", "arguments": {"a": 1}})
        );
        write(&program, "not json").await;
        assert_eq!(read(&mut program).await["error"]["code"], PARSE_ERROR);
        write(&program, r#"{"jsonrpc":"2.0","id":6,"method":"nope"}"#).await;
        assert_eq!(read(&mut program).await["error"]["code"], METHOD_NOT_FOUND);
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call"}"#,
        )
        .await;
        assert_eq!(read(&mut program).await["error"]["code"], INVALID_PARAMS);
        write(&program, &format!(r#"{{"x":"{}"}}"#, "y".repeat(2000))).await;
        let answer = read(&mut program).await;
        assert_eq!(answer["error"]["code"], INVALID_REQUEST);
        assert_eq!(answer["error"]["message"], "the request is too large");
        cancel.cancel();
    }

    #[tokio::test]
    async fn limits_running_calls_and_cancels_them() {
        let (mut program, cancel, _serving) = start();
        let slow = |id: u32| {
            format!(
                r#"{{"jsonrpc":"2.0","id":{id},"method":"tools/call","params":{{"name":"slow"}}}}"#
            )
        };
        write(&program, &slow(1)).await;
        write(&program, &slow(1)).await;
        assert_eq!(
            read(&mut program).await["error"]["message"],
            "a call with this id is still running"
        );
        write(&program, &slow(2)).await;
        write(&program, &slow(3)).await;
        let answer = read(&mut program).await;
        assert_eq!(answer["error"]["code"], BUSY);
        assert_eq!(answer["error"]["message"], "too many calls");
        write(
            &program,
            r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}"#,
        )
        .await;
        write(&program, &slow(3)).await;
        write(&program, r#"{"jsonrpc":"2.0","id":9,"method":"ping"}"#).await;
        assert_eq!(
            read(&mut program).await["id"],
            9,
            "the cancelled call made room"
        );
        cancel.cancel();
    }

    #[tokio::test]
    async fn tells_the_client_when_the_tools_it_listed_change() {
        let (pipe, mut program) = testing::pipe();
        let cancel = CancellationToken::new();
        let (changed, changes) = watch::channel(0u64);
        tokio::spawn({
            let cancel = cancel.clone();
            async move {
                serve_changing(&SETTINGS, Arc::new(Echo), pipe, cancel, Some(changes)).await;
            }
        });
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
        )
        .await;
        assert_eq!(
            read(&mut program).await["result"]["capabilities"]["tools"]["listChanged"],
            true
        );
        write(
            &program,
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#,
        )
        .await;
        assert_eq!(read(&mut program).await["id"], 2);
        changed.send_replace(1);
        assert_eq!(
            read(&mut program).await,
            json!({"jsonrpc": "2.0", "method": "notifications/tools/list_changed"})
        );
        cancel.cancel();
    }

    #[tokio::test]
    async fn too_many_bad_lines_close_the_connection() {
        let (mut program, _cancel, serving) = start();
        for _ in 0..=MAX_BAD_LINES {
            write(&program, "{}").await;
            let _ = read(&mut program).await;
        }
        tokio::time::timeout(Duration::from_secs(5), serving)
            .await
            .expect("the connection closes")
            .unwrap();
    }
}
