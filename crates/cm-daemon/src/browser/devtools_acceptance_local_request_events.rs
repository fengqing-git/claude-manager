use std::io;
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};

use super::{Config, Result, ensure};
use crate::browser::devtools::Connection;

const LIMIT: usize = 256;
pub(super) const RESERVED_IDS: u32 = 41;

#[path = "devtools_acceptance_local_request_events_frames.rs"]
mod frames;

#[path = "devtools_acceptance_local_frame_tree.rs"]
mod frame_tree;

#[path = "devtools_acceptance_local_frame_documents.rs"]
mod documents;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Kind {
    Fetch,
    Image,
    Iframe,
    Form,
    WebSocket,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Expected {
    pub(super) kind: Kind,
    pub(super) url: String,
}

#[derive(Clone, Debug, Serialize)]
struct State {
    #[serde(flatten)]
    expected: Expected,
    request_id: Option<String>,
    session_id: Option<String>,
    frame_id: Option<String>,
    resource_type: Option<String>,
    request_method: Option<String>,
    error: Option<String>,
    blocked_reason: Option<String>,
    canceled: Option<bool>,
    closed: bool,
}

pub(super) struct Matcher {
    states: Vec<State>,
    last_owned_event: Option<Value>,
}

fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn text<'a>(value: &'a Value, field: &'static str) -> Result<&'a str> {
    value
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= 512)
        .ok_or_else(|| {
            io::Error::other(format!(
                "denial field {field} expected a nonempty string of at most 512 bytes; actual {}",
                value_kind(value)
            ))
            .into()
        })
}

fn policy_error(value: &str) -> bool {
    value.contains("net::ERR_NETWORK_ACCESS_DENIED") || value.contains("net::ERR_BLOCKED_BY_CLIENT")
}

impl Matcher {
    pub(super) fn new(expected: &[Expected]) -> Result<Self> {
        ensure(
            !expected.is_empty() && expected.len() <= 8,
            "invalid denial request count",
        )?;
        let mut urls = std::collections::BTreeSet::new();
        for item in expected {
            let url = url::Url::parse(&item.url)?;
            ensure(
                item.url.len() <= 512
                    && url.host_str() == Some("host.cm.localhost")
                    && url.port().is_some()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
                    && url.path().starts_with("/cm-local-")
                    && url.scheme()
                        == (if item.kind == Kind::WebSocket {
                            "ws"
                        } else {
                            "http"
                        })
                    && urls.insert(&item.url),
                "invalid or duplicate owned denial URL",
            )?;
        }
        Ok(Self {
            states: expected
                .iter()
                .cloned()
                .map(|expected| State {
                    expected,
                    request_id: None,
                    session_id: None,
                    frame_id: None,
                    resource_type: None,
                    request_method: None,
                    error: None,
                    blocked_reason: None,
                    canceled: None,
                    closed: false,
                })
                .collect(),
            last_owned_event: None,
        })
    }

    fn note(&mut self, index: usize, method: &'static str, params: &Value) {
        let state = &self.states[index];
        let mut fields = serde_json::Map::new();
        for (name, value) in [
            ("requestId", &params["requestId"]),
            ("frameId", &params["frameId"]),
            ("errorText", &params["errorText"]),
            ("errorMessage", &params["errorMessage"]),
            ("blockedReason", &params["blockedReason"]),
            ("type", &params["type"]),
            ("request.method", &params["request"]["method"]),
        ] {
            fields.insert(
                name.into(),
                json!({"type":value_kind(value),"string_bytes":value.as_str().map(str::len)}),
            );
        }
        let blocked = params["blockedReason"].as_str().filter(|value| {
            matches!(
                *value,
                "other" | "csp" | "mixed-content" | "origin" | "inspector" | "subresource-filter"
            )
        });
        let id = params["requestId"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 512);
        self.last_owned_event = Some(json!({"method":method,"kind":state.expected.kind,
            "owned_url":state.expected.url,"owned_request_id":id,"fields":fields,
            "blocked_reason":blocked,"canceled":params["canceled"].as_bool()}));
    }

    pub(super) fn feed(&mut self, packet: &Value) -> Result<()> {
        let method = packet["method"].as_str().unwrap_or("");
        let params = &packet["params"];
        if matches!(
            method,
            "Network.requestWillBeSent" | "Network.webSocketCreated"
        ) {
            let url = if method == "Network.webSocketCreated" {
                &params["url"]
            } else {
                &params["request"]["url"]
            };
            let Some(index) = self
                .states
                .iter()
                .position(|state| url.as_str() == Some(state.expected.url.as_str()))
            else {
                return Ok(());
            };
            self.note(
                index,
                if method == "Network.webSocketCreated" {
                    "Network.webSocketCreated"
                } else {
                    "Network.requestWillBeSent"
                },
                params,
            );
            let id = text(&params["requestId"], "requestId")?;
            ensure(
                self.states.iter().all(|state| {
                    state.request_id.as_deref() != Some(id)
                        || state.session_id.as_deref() != packet["sessionId"].as_str()
                }),
                "denial request ID was reused",
            )?;
            let state = &mut self.states[index];
            ensure(
                state.request_id.is_none(),
                "owned denial URL was requested more than once",
            )?;
            if state.expected.kind == Kind::WebSocket {
                ensure(
                    method == "Network.webSocketCreated",
                    "missing actual WebSocket creation",
                )?;
            } else {
                let kind = match state.expected.kind {
                    Kind::Fetch => "Fetch",
                    Kind::Image => "Image",
                    _ => "Document",
                };
                let verb = if state.expected.kind == Kind::Form {
                    "POST"
                } else {
                    "GET"
                };
                ensure(
                    method == "Network.requestWillBeSent"
                        && params["type"] == kind
                        && params["request"]["method"] == verb,
                    "denial resource type or method differs",
                )?;
                state.resource_type = Some(kind.into());
                state.request_method = Some(verb.into());
                if matches!(state.expected.kind, Kind::Iframe | Kind::Form) {
                    state.frame_id = Some(text(&params["frameId"], "frameId")?.to_owned());
                }
            }
            state.request_id = Some(id.to_owned());
            state.session_id = packet["sessionId"].as_str().map(str::to_owned);
            return Ok(());
        }
        let Some(index) = self.states.iter().position(|state| {
            state.request_id.as_deref() == params["requestId"].as_str()
                && state.request_id.is_some()
                && state.session_id.as_deref() == packet["sessionId"].as_str()
        }) else {
            return Ok(());
        };
        let observed_method = match method {
            "Network.loadingFailed" => "Network.loadingFailed",
            "Network.webSocketFrameError" => "Network.webSocketFrameError",
            "Network.webSocketClosed" => "Network.webSocketClosed",
            "Network.responseReceived" => "Network.responseReceived",
            "Network.loadingFinished" => "Network.loadingFinished",
            "Network.webSocketHandshakeResponseReceived" => {
                "Network.webSocketHandshakeResponseReceived"
            }
            _ => return Ok(()),
        };
        self.note(index, observed_method, params);
        let state = &mut self.states[index];
        match method {
            "Network.loadingFailed" if state.expected.kind != Kind::WebSocket => {
                // Blink reports blocked subresources with an empty errorText.
                let blocked = matches!(state.expected.kind, Kind::Fetch | Kind::Image)
                    && params["errorText"].as_str() == Some("")
                    && params["blockedReason"] == "other"
                    && params["canceled"] == false
                    && params["type"].as_str() == state.resource_type.as_deref();
                let error = if blocked {
                    ""
                } else {
                    let error = text(&params["errorText"], "errorText")?;
                    ensure(
                        policy_error(error),
                        "request failed without an explicit access-policy error",
                    )?;
                    error
                };
                state.error = Some(error.to_owned());
                state.blocked_reason = blocked.then(|| "other".to_owned());
                state.canceled = params["canceled"].as_bool();
            }
            "Network.webSocketFrameError" if state.expected.kind == Kind::WebSocket => {
                let error = text(&params["errorMessage"], "errorMessage")?;
                ensure(
                    policy_error(error),
                    "WebSocket failed without an explicit access-policy error",
                )?;
                state.error = Some(error.to_owned());
            }
            "Network.webSocketClosed" if state.expected.kind == Kind::WebSocket => {
                state.closed = true
            }
            "Network.responseReceived"
            | "Network.loadingFinished"
            | "Network.webSocketHandshakeResponseReceived" => {
                return Err(io::Error::other(
                    "a denied request received a successful network response",
                )
                .into());
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn complete(&self) -> bool {
        self.states.iter().all(|state| {
            state.request_id.is_some()
                && state.error.is_some()
                && (state.expected.kind != Kind::WebSocket || state.closed)
        })
    }
}

#[path = "devtools_acceptance_local_request_events_collect.rs"]
mod collector;
pub(super) use collector::collect;

#[cfg(test)]
#[path = "devtools_acceptance_local_request_events_tests.rs"]
mod tests;
