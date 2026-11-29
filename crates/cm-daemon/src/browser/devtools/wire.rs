use std::io;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

pub(super) const CHUNK: usize = 32768;
pub(super) const INPUT_LIMIT: usize = 4 * 1024 * 1024;
pub(super) const OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
pub(super) const BUFFER_LIMIT: usize = 32 * 1024 * 1024;

pub(super) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid private DevTools frame")
}

pub(super) fn generation(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(super) fn command(op: &str, generation: &str) -> Vec<u8> {
    json!({"v":1,"op":op,"generation":generation})
        .to_string()
        .into_bytes()
}

pub(super) fn encode(generation: &str, message: &Value) -> io::Result<Vec<Vec<u8>>> {
    if !self::generation(generation) || !message.is_object() {
        return Err(invalid());
    }
    let body = serde_json::to_vec(message)?;
    if body.is_empty() || body.len() > INPUT_LIMIT {
        return Err(invalid());
    }
    let count = body.len().div_ceil(CHUNK);
    body.chunks(CHUNK)
        .enumerate()
        .map(|(index, bytes)| {
            serde_json::to_vec(&json!({
                "v":1,"op":"devtools","generation":generation,
                "index":index,"last":index + 1 == count,"data":STANDARD.encode(bytes)
            }))
            .map_err(io::Error::other)
        })
        .collect()
}

pub(super) enum Event<'a> {
    Attached(&'a str),
    Ended {
        generation: &'a str,
        reason: &'a str,
    },
    Data {
        generation: &'a str,
        index: u64,
        last: bool,
        bytes: Vec<u8>,
    },
}

pub(super) fn decode(frame: &Value) -> io::Result<Event<'_>> {
    let fields = frame.as_object().ok_or_else(invalid)?;
    if frame.get("v").and_then(Value::as_u64) != Some(1) {
        return Err(invalid());
    }
    let generation = frame
        .get("generation")
        .and_then(Value::as_str)
        .filter(|text| self::generation(text))
        .ok_or_else(invalid)?;
    let exact = |wanted: &[&str]| {
        fields.len() == wanted.len() && wanted.iter().all(|key| fields.contains_key(*key))
    };
    match frame.get("event").and_then(Value::as_str) {
        Some("devtools_attached") if exact(&["v", "event", "generation"]) => {
            Ok(Event::Attached(generation))
        }
        Some("devtools_detached" | "devtools_error")
            if exact(&["v", "event", "generation", "reason"]) =>
        {
            let reason = frame
                .get("reason")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            Ok(Event::Ended { generation, reason })
        }
        Some("devtools") if exact(&["v", "event", "generation", "index", "last", "data"]) => {
            let index = frame
                .get("index")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            let last = frame
                .get("last")
                .and_then(Value::as_bool)
                .ok_or_else(invalid)?;
            let data = frame
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            if data.len() > CHUNK.div_ceil(3) * 4 {
                return Err(invalid());
            }
            let bytes = STANDARD.decode(data).map_err(|_| invalid())?;
            if bytes.len() > CHUNK || (!last && bytes.is_empty()) || STANDARD.encode(&bytes) != data
            {
                return Err(invalid());
            }
            Ok(Event::Data {
                generation,
                index,
                last,
                bytes,
            })
        }
        _ => Err(invalid()),
    }
}

#[derive(Default)]
pub(super) struct Assembly {
    next: u64,
    pub(super) bytes: Vec<u8>,
}

impl Assembly {
    pub(super) fn push(
        &mut self,
        index: u64,
        last: bool,
        bytes: &[u8],
    ) -> io::Result<Option<Value>> {
        if index != self.next || bytes.len() > OUTPUT_LIMIT.saturating_sub(self.bytes.len()) {
            return Err(invalid());
        }
        self.bytes.extend_from_slice(bytes);
        self.next += 1;
        if !last {
            return Ok(None);
        }
        let message: Value = serde_json::from_slice(&self.bytes)?;
        if !message.is_object() {
            return Err(invalid());
        }
        self.bytes = Vec::new();
        self.next = 0;
        Ok(Some(message))
    }
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;
