use std::io;

use cm_model::BrowserLocalServiceTarget;
use serde::Deserialize;
use serde_json::{Value, value::RawValue};

use super::protocol::invalid;

pub(super) const FRAME_LIMIT: usize = 32 * 1024;
const REQUEST_LIMIT: usize = 1024;
const MAX_ID: u64 = 9_007_199_254_740_991;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Command {
    List,
    Set {
        target: BrowserLocalServiceTarget,
        port: u16,
        enabled: bool,
    },
    Remove {
        target: BrowserLocalServiceTarget,
        port: u16,
    },
}

#[derive(Debug)]
pub(super) struct Request {
    pub(super) id: u64,
    pub(super) command: Command,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame<'a> {
    v: u8,
    channel: &'a str,
    #[serde(borrow)]
    message: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message<'a> {
    id: u64,
    method: Method,
    #[serde(borrow)]
    params: &'a RawValue,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    List,
    Set,
    Remove,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    target: BrowserLocalServiceTarget,
    port: u16,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Remove {
    target: BrowserLocalServiceTarget,
    port: u16,
}

pub(super) fn validate_frame(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > FRAME_LIMIT {
        return Err(invalid());
    }
    let frame: Frame<'_> = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if frame.v != 1 || frame.channel != "local_services" {
        return Err(invalid());
    }
    decode(frame.message.get()).map(|_| ())
}

fn decode(raw: &str) -> io::Result<Request> {
    if raw.len() > REQUEST_LIMIT {
        return Err(invalid());
    }
    let message: Message<'_> = serde_json::from_str(raw).map_err(|_| invalid())?;
    if !(1..=MAX_ID).contains(&message.id) {
        return Err(invalid());
    }
    let command = match message.method {
        Method::List => {
            let _: Empty = serde_json::from_str(message.params.get()).map_err(|_| invalid())?;
            Command::List
        }
        Method::Set => {
            let params: Set = serde_json::from_str(message.params.get()).map_err(|_| invalid())?;
            if params.port == 0 {
                return Err(invalid());
            }
            Command::Set {
                target: params.target,
                port: params.port,
                enabled: params.enabled,
            }
        }
        Method::Remove => {
            let params: Remove =
                serde_json::from_str(message.params.get()).map_err(|_| invalid())?;
            if params.port == 0 {
                return Err(invalid());
            }
            Command::Remove {
                target: params.target,
                port: params.port,
            }
        }
    };
    Ok(Request {
        id: message.id,
        command,
    })
}

#[derive(Default)]
pub(super) struct Requests {
    last: u64,
}

impl Requests {
    pub(super) fn accept(&mut self, value: &Value) -> io::Result<Request> {
        let request = decode(&serde_json::to_string(value).map_err(|_| invalid())?)?;
        if request.id <= self.last {
            return Err(invalid());
        }
        self.last = request.id;
        Ok(request)
    }
}

#[cfg(test)]
#[path = "local_tools_protocol_tests.rs"]
mod tests;
