//! `codex app-server` over its pipes: one JSON message a line, requests and answers by id both
//! ways, notifications without one. Lines are bounded like every program's; one that is not
//! JSON is skipped.

use std::collections::VecDeque;

use cm_proto::{ExitStatus, TeamJobItem};
use serde_json::{Value, json};

use super::super::program::process::{Heard, Program};
use crate::team::lines::Lines;

/// JSON-RPC's code for a method nobody knows.
pub(super) const UNKNOWN_METHOD: i64 = -32601;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refused {
    pub(super) code: i64,
    pub(super) message: String,
}

#[derive(Debug)]
pub(super) enum Incoming {
    Answer {
        id: u64,
        result: Result<Value, Refused>,
    },
    Notice {
        method: String,
        params: Value,
    },
    /// It asks something of us.
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Stderr(Vec<TeamJobItem>),
    Ended(Option<ExitStatus>),
}

pub(super) struct Rpc {
    program: Program,
    lines: Lines,
    heard: VecDeque<Incoming>,
    next_id: u64,
}

impl Rpc {
    pub(super) fn new(program: Program) -> Self {
        Self {
            program,
            lines: Lines::default(),
            heard: VecDeque::new(),
            next_id: 1,
        }
    }

    async fn send(&mut self, message: &Value) {
        self.program.write(format!("{message}\n")).await;
    }

    /// Asks `method`; the answer comes with the id this gives.
    pub(super) async fn ask(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"id": id, "method": method, "params": params}))
            .await;
        id
    }

    pub(super) async fn notify(&mut self, method: &str) {
        self.send(&json!({ "method": method })).await;
    }

    pub(super) async fn answer(&mut self, id: &Value, result: Value) {
        self.send(&json!({"id": id, "result": result})).await;
    }

    pub(super) async fn refuse(&mut self, id: &Value, message: &str) {
        self.send(&json!({"id": id, "error": {"code": UNKNOWN_METHOD, "message": message}}))
            .await;
    }

    /// The next thing it says. Waiting may be given up at any point.
    pub(super) async fn next(&mut self) -> Incoming {
        loop {
            if let Some(incoming) = self.heard.pop_front() {
                return incoming;
            }
            match self.program.next().await {
                Heard::Stdout(bytes) => {
                    let heard = &mut self.heard;
                    self.lines.push(&bytes, |line| heard.extend(read(line)));
                }
                Heard::Stderr(lines) => return Incoming::Stderr(lines),
                Heard::Ended(status) => return Incoming::Ended(status),
            }
        }
    }

    pub(super) fn stderr(&self) -> String {
        self.program.stderr()
    }

    /// Ends the program and everything it started.
    pub(super) async fn end(self) {
        self.program.end().await;
    }
}

fn read(line: &[u8]) -> Option<Incoming> {
    let mut value: Value = serde_json::from_slice(line).ok()?;
    let id = value.get("id").cloned().filter(|id| !id.is_null());
    let method = value
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let params = value
        .get_mut("params")
        .map(Value::take)
        .unwrap_or(Value::Null);
    match (id, method) {
        (Some(id), Some(method)) => Some(Incoming::Request { id, method, params }),
        (None, Some(method)) => Some(Incoming::Notice { method, params }),
        (Some(id), None) => {
            let id = id.as_u64()?;
            let result = match value.get("error") {
                Some(error) if !error.is_null() => Err(Refused {
                    code: error.get("code").and_then(Value::as_i64).unwrap_or(0),
                    message: error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                }),
                _ => Ok(value
                    .get_mut("result")
                    .map(Value::take)
                    .unwrap_or(Value::Null)),
            };
            Some(Incoming::Answer { id, result })
        }
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_answers_notices_and_requests_apart() {
        assert!(matches!(
            read(br#"{"id":3,"result":{"a":1}}"#),
            Some(Incoming::Answer {
                id: 3,
                result: Ok(_)
            })
        ));
        let Some(Incoming::Answer {
            result: Err(refused),
            ..
        }) = read(br#"{"id":4,"error":{"code":-32600,"message":"no"}}"#)
        else {
            panic!("an error answer");
        };
        assert_eq!(refused.code, -32600);
        assert!(matches!(
            read(br#"{"method":"turn/started","params":{}}"#),
            Some(Incoming::Notice { .. })
        ));
        assert!(matches!(
            read(br#"{"id":0,"method":"item/tool/requestUserInput","params":{}}"#),
            Some(Incoming::Request { .. })
        ));
        assert!(read(b"not json").is_none());
        assert!(read(b"{}").is_none());
    }
}
