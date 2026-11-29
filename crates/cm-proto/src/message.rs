//! Control messages on a request connection.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::ApiError;
use crate::event::Event;

/// `{"id":7,"method":"instance.start","params":{…}}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Request {
    pub id: u32,
    pub method: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub params: Value,
}

/// `{"id":7,"result":…}` or `{"id":7,"error":{…}}`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Response {
    pub id: u32,
    #[serde(flatten)]
    pub body: ResponseBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ResponseBody {
    Result(#[cfg_attr(feature = "ts", ts(type = "unknown"))] Value),
    Error(ApiError),
}

impl Response {
    pub fn new(id: u32, outcome: Result<Value, ApiError>) -> Self {
        let body = match outcome {
            Ok(value) => ResponseBody::Result(value),
            Err(error) => ResponseBody::Error(error),
        };
        Self { id, body }
    }

    pub fn into_result(self) -> Result<Value, ApiError> {
        match self.body {
            ResponseBody::Result(value) => Ok(value),
            ResponseBody::Error(error) => Err(error),
        }
    }
}

/// Anything the daemon sends on a request connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ServerMessage {
    Response(Response),
    /// Boxed: events are much larger than responses.
    Event(Box<Event>),
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::error::ErrorCode;

    #[test]
    fn responses_carry_result_or_error() {
        let ok = Response::new(7, Ok(json!({"a": 1})));
        assert_eq!(
            serde_json::to_value(&ok).unwrap(),
            json!({"id": 7, "result": {"a": 1}})
        );
        let failed = Response::new(8, Err(ApiError::new(ErrorCode::NotFound, "missing")));
        assert_eq!(
            serde_json::to_value(&failed).unwrap(),
            json!({"id": 8, "error": {"code": "not_found", "message": "missing"}})
        );
        let unit = Response::new(9, Ok(Value::Null));
        let parsed: Response =
            serde_json::from_str(&serde_json::to_string(&unit).unwrap()).unwrap();
        assert_eq!(parsed, unit);
    }

    #[test]
    fn server_messages_tell_responses_from_events() {
        let response: ServerMessage =
            serde_json::from_value(json!({"id": 1, "result": null})).unwrap();
        assert!(matches!(response, ServerMessage::Response(_)));
        let event: ServerMessage =
            serde_json::from_value(json!({"event": "daemon.stopping"})).unwrap();
        assert_eq!(event, ServerMessage::Event(Box::new(Event::DaemonStopping)));
    }

    #[test]
    fn params_default_to_null() {
        let request: Request =
            serde_json::from_value(json!({"id": 1, "method": "system.status"})).unwrap();
        assert_eq!(request.params, Value::Null);
    }
}
