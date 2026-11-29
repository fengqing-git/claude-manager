use std::io;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt};

pub(super) const MCP_LIMIT: usize = 32 * 1024 * 1024;
pub(super) const REQUEST_LIMIT: usize = 4 * 1024 * 1024;

pub(super) fn wrap(channel: &str, message: Value) -> io::Result<Vec<u8>> {
    let mut bytes = serde_json::to_vec(&json!({"v":1,"channel":channel,"message":message}))?;
    if bytes.len() > MCP_LIMIT
        || (channel == "local_services" && bytes.len() >= super::local_tools_protocol::FRAME_LIMIT)
    {
        return Err(invalid());
    }
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn unwrap(frame: Value) -> io::Result<(String, Value)> {
    let object = frame.as_object().ok_or_else(invalid)?;
    if object.len() != 3
        || frame.get("v").and_then(Value::as_u64) != Some(1)
        || !frame.get("message").is_some_and(Value::is_object)
    {
        return Err(invalid());
    }
    let channel = frame
        .get("channel")
        .and_then(Value::as_str)
        .filter(|name| matches!(*name, "mcp" | "cdp" | "roots" | "local_services" | "closed"))
        .ok_or_else(invalid)?
        .to_owned();
    Ok((channel, frame["message"].clone()))
}

pub(super) async fn read(reader: &mut (impl AsyncBufRead + Unpin)) -> io::Result<Option<Value>> {
    let mut bytes = Vec::new();
    let count = reader
        .take((MCP_LIMIT + 1) as u64)
        .read_until(b'\n', &mut bytes)
        .await?;
    if count == 0 {
        return Ok(None);
    }
    if count > MCP_LIMIT || bytes.last() != Some(&b'\n') {
        return Err(invalid());
    }
    let message: Value = serde_json::from_slice(&bytes)?;
    if !message.is_object() {
        return Err(invalid());
    }
    if message.get("channel").and_then(Value::as_str) == Some("roots") {
        if bytes.len() > 256 {
            return Err(invalid());
        }
        // Parser diagnostics can contain untrusted values; expose only a fixed protocol error.
        let request: RootsFrame = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if request.v != 1 || request.channel != "roots" {
            return Err(invalid());
        }
        validate_roots_id(request.message.id)?;
    }
    if message.get("channel").and_then(Value::as_str) == Some("local_services") {
        super::local_tools_protocol::validate_frame(&bytes)?;
    }
    Ok(Some(message))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootsFrame {
    v: u8,
    channel: String,
    message: RootsRequest,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RootsRequest {
    id: u64,
}

fn validate_roots_id(id: u64) -> io::Result<u64> {
    if (1..=9_007_199_254_740_991).contains(&id) {
        Ok(id)
    } else {
        Err(invalid())
    }
}

#[derive(Default)]
pub(super) struct RootsRequests {
    last: u64,
}

impl RootsRequests {
    pub(super) fn accept(&mut self, message: Value) -> io::Result<u64> {
        let object = message.as_object().ok_or_else(invalid)?;
        if object.len() != 1 {
            return Err(invalid());
        }
        let id = validate_roots_id(
            object
                .get("id")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?,
        )?;
        if id <= self.last {
            return Err(invalid());
        }
        self.last = id;
        Ok(id)
    }
}

pub(super) fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid built-in Chrome DevTools message",
    )
}

#[derive(Default)]
pub(super) struct Requests {
    buffer: Vec<u8>,
}

impl Requests {
    pub(super) fn push(&mut self, chunk: &[u8]) -> io::Result<Vec<Value>> {
        let mut messages = Vec::new();
        for part in chunk.split_inclusive(|byte| *byte == b'\n') {
            if part.len() > REQUEST_LIMIT.saturating_sub(self.buffer.len()) {
                return Err(invalid());
            }
            self.buffer.extend_from_slice(part);
            if part.last() == Some(&b'\n') {
                let message: Value = serde_json::from_slice(&self.buffer)?;
                if !message.is_object() {
                    return Err(invalid());
                }
                messages.push(message);
                self.buffer.clear();
            }
        }
        Ok(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guest_properties_never_become_a_control_channel() {
        let guest = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","channel":"cdp","message":{"method":"Browser.close"}});
        let wrapped: Value = serde_json::from_slice(&wrap("mcp", guest.clone()).unwrap()).unwrap();
        let (channel, message) = unwrap(wrapped).unwrap();
        assert_eq!(channel, "mcp");
        assert_eq!(message, guest);
        assert!(unwrap(json!({"v":1,"channel":"other-account","message":{}})).is_err());
        assert!(unwrap(json!({"v":1,"channel":"cdp","message":{},"account":"other"})).is_err());
    }
    #[test]
    fn fragmented_requests_keep_json_strings_out_of_the_control_protocol() {
        let mut requests = Requests::default();
        assert!(requests.push(b"{\"id\":").unwrap().is_empty());
        assert_eq!(
            requests.push(b"1}\n{\"id\":2}\n").unwrap(),
            vec![json!({"id":1}), json!({"id":2})]
        );
        assert!(requests.push(&vec![b'x'; REQUEST_LIMIT + 1]).is_err());
    }

    #[test]
    fn roots_requests_are_bounded_pathless_and_cannot_replay_ids() {
        let mut requests = RootsRequests::default();
        for message in [
            json!({"id":0}),
            json!({"id":-1}),
            json!({"id":1.0}),
            json!({"id":9_007_199_254_740_992_u64}),
            json!({"id":"1"}),
            json!({"id":1,"path":"/another-account"}),
            json!({"id":1,"valid":true}),
            json!({}),
        ] {
            assert!(requests.accept(message).is_err());
        }
        assert_eq!(requests.accept(json!({"id":2})).unwrap(), 2);
        assert!(requests.accept(json!({"id":2})).is_err());
        assert!(requests.accept(json!({"id":1})).is_err());
        assert_eq!(
            requests
                .accept(json!({"id":9_007_199_254_740_991_u64}))
                .unwrap(),
            9_007_199_254_740_991
        );
    }

    #[tokio::test]
    async fn roots_wire_rejects_duplicate_keys_and_untrusted_metadata_fields() {
        for raw in [
            r#"{"v":1,"channel":"roots","message":{"id":1,"id":2}}"#,
            r#"{"v":1,"channel":"roots","message":{"id":"not-a-loggable-secret","id":2}}"#,
            r#"{"v":1,"v":1,"channel":"roots","message":{"id":1}}"#,
            r#"{"v":1,"channel":"roots","message":{"id":1,"path":"/private"}}"#,
            r#"{"v":1,"channel":"roots","message":{"id":1,"valid":true}}"#,
            r#"{"v":1,"channel":"roots","message":{"id":0}}"#,
        ] {
            let bytes = format!("{raw}\n").into_bytes();
            let error = read(&mut bytes.as_slice()).await.unwrap_err();
            assert!(!error.to_string().contains("not-a-loggable-secret"));
        }
        let guest = json!({"channel":"roots","message":{"id":1,"path":"/private"}});
        let frame = wrap("mcp", guest.clone()).unwrap();
        let (channel, message) =
            unwrap(read(&mut frame.as_slice()).await.unwrap().unwrap()).unwrap();
        assert_eq!(channel, "mcp");
        assert_eq!(message, guest);
    }
}
