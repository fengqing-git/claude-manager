//! MCP over stdio: newline-delimited JSON-RPC 2.0. Only what a tools server needs.

use serde_json::{Value, json};

/// Newest first; an unknown version from the client gets the newest.
pub(crate) const PROTOCOL_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub(crate) const PARSE_ERROR: i64 = -32700;
pub(crate) const INVALID_REQUEST: i64 = -32600;
pub(crate) const METHOD_NOT_FOUND: i64 = -32601;
pub(crate) const INVALID_PARAMS: i64 = -32602;

#[derive(Debug, PartialEq)]
pub(crate) enum Message {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// Unreadable; answered with this error when it carried an id.
    Invalid {
        id: Option<Value>,
        code: i64,
        message: &'static str,
    },
    /// A response: we never send requests, so there is nothing to match it with.
    Response,
}

pub(crate) fn parse(line: &str) -> Message {
    let Ok(value) = serde_json::from_str::<Value>(line) else {
        return Message::Invalid {
            id: Some(Value::Null),
            code: PARSE_ERROR,
            message: "not JSON",
        };
    };
    let Value::Object(mut object) = value else {
        return Message::Invalid {
            id: Some(Value::Null),
            code: INVALID_REQUEST,
            message: "not a JSON-RPC message",
        };
    };
    let id = object.remove("id").filter(is_valid_id);
    let params = object.remove("params").unwrap_or(Value::Null);
    match object.remove("method") {
        Some(Value::String(method)) => match id {
            Some(id) => Message::Request { id, method, params },
            None => Message::Notification { method, params },
        },
        Some(_) => Message::Invalid {
            id,
            code: INVALID_REQUEST,
            message: "method must be a string",
        },
        None if object.contains_key("result") || object.contains_key("error") => Message::Response,
        None => Message::Invalid {
            id,
            code: INVALID_REQUEST,
            message: "no method",
        },
    }
}

fn is_valid_id(id: &Value) -> bool {
    matches!(id, Value::String(_) | Value::Number(_))
}

pub(crate) fn result(id: &Value, result: Value) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
}

pub(crate) fn error(id: &Value, code: i64, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/// The version to answer `initialize` with.
pub(crate) fn negotiate(requested: Option<&str>) -> &'static str {
    requested
        .and_then(|requested| {
            PROTOCOL_VERSIONS
                .iter()
                .find(|known| **known == requested)
                .copied()
        })
        .unwrap_or(PROTOCOL_VERSIONS[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_requests_notifications_and_responses_apart() {
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#),
            Message::Request {
                id: json!(1),
                method: "tools/list".into(),
                params: Value::Null
            }
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
            Message::Notification {
                method: "notifications/initialized".into(),
                params: Value::Null
            }
        );
        assert_eq!(
            parse(r#"{"jsonrpc":"2.0","id":"a","result":{}}"#),
            Message::Response
        );
    }

    #[test]
    fn reports_what_cannot_be_read() {
        assert!(matches!(
            parse("{"),
            Message::Invalid {
                code: PARSE_ERROR,
                ..
            }
        ));
        assert!(matches!(
            parse(r#"{"id":3,"method":7}"#),
            Message::Invalid {
                id: Some(_),
                code: INVALID_REQUEST,
                ..
            }
        ));
        assert!(matches!(parse("[1]"), Message::Invalid { .. }));
    }

    #[test]
    fn answers_with_the_clients_version_when_known() {
        assert_eq!(negotiate(Some("2025-03-26")), "2025-03-26");
        assert_eq!(negotiate(Some("1999-01-01")), PROTOCOL_VERSIONS[0]);
        assert_eq!(negotiate(None), PROTOCOL_VERSIONS[0]);
    }
}
