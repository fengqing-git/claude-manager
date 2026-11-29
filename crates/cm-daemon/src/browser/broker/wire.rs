use std::io;
use std::net::Ipv4Addr;
use std::num::NonZeroU32;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::BrowserLocalServiceTarget;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::super::local_services::{Endpoint, Source};

pub(super) const MAX_FRAME: usize = 65_536;
pub(super) const MAX_DATA: usize = 16_384;
const MAX_BASE64: usize = MAX_DATA.div_ceil(3) * 4;

#[derive(Debug, thiserror::Error)]
pub(crate) enum WireError {
    #[error("invalid browser broker protocol")]
    Invalid,
    #[error("browser broker endpoint I/O failed")]
    Io(#[from] io::Error),
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Request {
    Resolve {
        v: u8,
        id: NonZeroU32,
        host: String,
    },
    Connect {
        v: u8,
        id: NonZeroU32,
        connection: NonZeroU32,
        ip: Ipv4Addr,
        port: u16,
    },
    LocalCheck {
        v: u8,
        id: NonZeroU32,
        destination: LocalEndpoint,
        source: LocalSource,
    },
    LocalConnect {
        v: u8,
        id: NonZeroU32,
        connection: NonZeroU32,
        target: BrowserLocalServiceTarget,
        port: u16,
        policy_revision: NonZeroU32,
    },
    Read {
        v: u8,
        id: NonZeroU32,
        connection: NonZeroU32,
        limit: u32,
    },
    Write {
        v: u8,
        id: NonZeroU32,
        connection: NonZeroU32,
        data: String,
    },
    Close {
        v: u8,
        id: NonZeroU32,
        connection: NonZeroU32,
    },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LocalEndpoint {
    target: BrowserLocalServiceTarget,
    port: u16,
}

impl LocalEndpoint {
    fn validate(self) -> Result<Endpoint, WireError> {
        if self.port == 0 {
            return Err(WireError::Invalid);
        }
        Ok(Endpoint {
            target: self.target,
            port: self.port,
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum LocalSource {
    BrowserNavigation {},
    BackgroundWorker {
        initiator: LocalEndpoint,
    },
    Local {
        initiator: LocalEndpoint,
        top_frame: LocalEndpoint,
    },
}

impl LocalSource {
    fn validate(self) -> Result<Source, WireError> {
        Ok(match self {
            Self::BrowserNavigation {} => Source::BrowserNavigation,
            Self::BackgroundWorker { initiator } => Source::BackgroundWorker {
                initiator: initiator.validate()?,
            },
            Self::Local {
                initiator,
                top_frame,
            } => Source::Local {
                initiator: initiator.validate()?,
                top_frame: top_frame.validate()?,
            },
        })
    }
}

pub(super) enum Operation {
    Resolve(String),
    Connect {
        connection: u32,
        ip: Ipv4Addr,
        port: u16,
    },
    LocalCheck {
        destination: Endpoint,
        source: Source,
    },
    LocalConnect {
        connection: u32,
        destination: Endpoint,
        revision: u32,
    },
    Read {
        connection: u32,
        limit: usize,
    },
    Write {
        connection: u32,
        data: Vec<u8>,
    },
    Close(u32),
}

impl Request {
    pub(super) fn id(&self) -> u32 {
        match self {
            Self::Resolve { id, .. }
            | Self::Connect { id, .. }
            | Self::LocalCheck { id, .. }
            | Self::LocalConnect { id, .. }
            | Self::Read { id, .. }
            | Self::Write { id, .. }
            | Self::Close { id, .. } => id.get(),
        }
    }

    pub(super) fn validate(self) -> Result<Operation, WireError> {
        let version = match &self {
            Self::Resolve { v, .. }
            | Self::Connect { v, .. }
            | Self::LocalCheck { v, .. }
            | Self::LocalConnect { v, .. }
            | Self::Read { v, .. }
            | Self::Write { v, .. }
            | Self::Close { v, .. } => *v,
        };
        if version != 1 {
            return Err(WireError::Invalid);
        }
        Ok(match self {
            // Pages choose host names, so a bad one fails only its own lookup (`Registry::prepare`).
            Self::Resolve { host, .. } => Operation::Resolve(host),
            Self::Connect {
                connection,
                ip,
                port,
                ..
            } if port != 0 => Operation::Connect {
                connection: connection.get(),
                ip,
                port,
            },
            Self::LocalCheck {
                destination,
                source,
                ..
            } => Operation::LocalCheck {
                destination: destination.validate()?,
                source: source.validate()?,
            },
            Self::LocalConnect {
                connection,
                target,
                port,
                policy_revision,
                ..
            } if port != 0 && policy_revision.get() <= i32::MAX as u32 => Operation::LocalConnect {
                connection: connection.get(),
                destination: Endpoint { target, port },
                revision: policy_revision.get(),
            },
            Self::Read {
                connection, limit, ..
            } if (1..=MAX_DATA as u32).contains(&limit) => Operation::Read {
                connection: connection.get(),
                limit: limit as usize,
            },
            Self::Write {
                connection, data, ..
            } if data.len() <= MAX_BASE64 => {
                let decoded = STANDARD.decode(data).map_err(|_| WireError::Invalid)?;
                if decoded.len() > MAX_DATA {
                    return Err(WireError::Invalid);
                }
                Operation::Write {
                    connection: connection.get(),
                    data: decoded,
                }
            }
            Self::Close { connection, .. } => Operation::Close(connection.get()),
            _ => return Err(WireError::Invalid),
        })
    }
}

/// Accepts the names Chromium itself resolves: labels of letters, digits, `-` and `_`.
pub(super) fn normalize_host(host: &str) -> Option<String> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() || host.len() > 253 {
        return None;
    }
    if host.split('.').any(|label| {
        label.is_empty()
            || label.len() > 63
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    }) {
        return None;
    }
    Some(host.to_ascii_lowercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ErrorCode {
    Unavailable,
    Rejected,
    Timeout,
    Closed,
    Invalid,
    /// A private address while the account's LAN access is off; the core explains it.
    LanOff,
    /// A LAN host refused the connection.
    Refused,
    /// A LAN host could not be reached from this computer.
    Unreachable,
}

/// The error names a core knows. A core closes its whole channel on a name it does not
/// know, so cores packaged before LAN access get the nearest older name instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Vocabulary {
    Original,
    Lan,
}

impl ErrorCode {
    pub(super) fn for_core(self, vocabulary: Vocabulary) -> Self {
        match (vocabulary, self) {
            (Vocabulary::Lan, code) => code,
            (Vocabulary::Original, Self::LanOff) => Self::Rejected,
            (Vocabulary::Original, Self::Refused) => Self::Closed,
            (Vocabulary::Original, Self::Unreachable) => Self::Unavailable,
            (Vocabulary::Original, code) => code,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Response {
    v: u8,
    id: u32,
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    addresses: Option<Vec<Ipv4Addr>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<ErrorCode>,
}

pub(super) enum Payload {
    Empty,
    Addresses(Vec<Ipv4Addr>),
    Data(Vec<u8>),
    Count(usize),
}

impl Response {
    pub(super) fn success(id: u32, payload: Payload) -> Self {
        let mut response = Self {
            v: 1,
            id,
            ok: true,
            addresses: None,
            data: None,
            count: None,
            error: None,
        };
        match payload {
            Payload::Empty => {}
            Payload::Addresses(addresses) => response.addresses = Some(addresses),
            Payload::Data(data) => response.data = Some(STANDARD.encode(data)),
            Payload::Count(count) => response.count = Some(count),
        }
        response
    }

    pub(super) fn failure(id: u32, error: ErrorCode) -> Self {
        Self {
            v: 1,
            id,
            ok: false,
            addresses: None,
            data: None,
            count: None,
            error: Some(error),
        }
    }
}

pub(super) async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> Result<Option<Vec<u8>>, WireError> {
    let mut length = [0; 4];
    let first = reader.read(&mut length[..1]).await?;
    if first == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut length[1..]).await?;
    let length = u32::from_be_bytes(length) as usize;
    if !(1..=MAX_FRAME).contains(&length) {
        return Err(WireError::Invalid);
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).await?;
    Ok(Some(bytes))
}

pub(super) async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    response: &Response,
) -> Result<(), WireError> {
    let encoded = serde_json::to_vec(response).map_err(|_| WireError::Invalid)?;
    if !(1..=MAX_FRAME).contains(&encoded.len()) {
        return Err(WireError::Invalid);
    }
    writer
        .write_all(&(encoded.len() as u32).to_be_bytes())
        .await?;
    writer.write_all(&encoded).await?;
    writer.flush().await?;
    Ok(())
}

#[cfg(test)]
mod local_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lan_error_names_reach_only_cores_that_know_them() {
        let name = |code: ErrorCode| serde_json::to_value(code).unwrap();
        for (code, expected) in [
            (ErrorCode::LanOff, "lan_off"),
            (ErrorCode::Refused, "refused"),
            (ErrorCode::Unreachable, "unreachable"),
            (ErrorCode::Rejected, "rejected"),
        ] {
            assert_eq!(name(code.for_core(Vocabulary::Lan)), expected);
        }
        for (code, older) in [
            (ErrorCode::LanOff, "rejected"),
            (ErrorCode::Refused, "closed"),
            (ErrorCode::Unreachable, "unavailable"),
            (ErrorCode::Timeout, "timeout"),
        ] {
            assert_eq!(name(code.for_core(Vocabulary::Original)), older);
        }
    }

    #[test]
    fn host_names_follow_chromium_and_never_fail_the_frame() {
        assert_eq!(
            normalize_host("A_b.Example.com.").as_deref(),
            Some("a_b.example.com")
        );
        assert_eq!(
            normalize_host("-x-._srv.example.com").as_deref(),
            Some("-x-._srv.example.com")
        );
        for host in ["", "a..b", "a b.com", "a!b.com", "ex\u{e4}mple.com"] {
            assert_eq!(normalize_host(host), None, "{host:?}");
            let request: Request =
                serde_json::from_value(json!({"v":1,"op":"resolve","id":1,"host":host})).unwrap();
            assert!(request.validate().is_ok(), "{host:?}");
        }
    }

    #[test]
    fn local_routes_have_no_address_or_caller_selected_account() {
        for value in [
            json!({"v":1,"op":"local_connect","policy_revision":1,"id":1,"connection":1,"target":"host","port":3000,"ip":"10.0.0.1"}),
            json!({"v":1,"op":"local_connect","policy_revision":1,"id":1,"connection":1,"target":"host","port":3000,"account":"another"}),
            json!({"v":1,"op":"local_connect","policy_revision":1,"id":1,"connection":1,"target":"127.0.0.1","port":3000}),
            json!({"v":1,"op":"local_connect","policy_revision":1,"id":0,"connection":1,"target":"host","port":3000}),
            json!({"v":1,"op":"local_connect","policy_revision":1,"id":1,"connection":1,"target":"host","port":65536}),
        ] {
            assert!(serde_json::from_value::<Request>(value).is_err());
        }
        let value = json!({"v":1,"op":"local_connect","policy_revision":1,"id":1,"connection":1,"target":"guest","port":0});
        assert!(
            serde_json::from_value::<Request>(value)
                .unwrap()
                .validate()
                .is_err()
        );
    }

    #[test]
    fn request_sources_are_exact_and_local_origins_require_nonzero_ports() {
        for source in [
            json!({"kind":"external"}),
            json!({"kind":"browser_navigation","host":"localhost"}),
            json!({"kind":"local","initiator":{"target":"guest","port":3000}}),
            json!({"kind":"local","initiator":{"target":"guest","port":3000,"origin":"https://example.invalid"},"top_frame":{"target":"guest","port":3000}}),
        ] {
            assert!(serde_json::from_value::<Request>(json!({"v":1,"op":"local_check","id":1,"destination":{"target":"host","port":3000},"source":source})).is_err());
        }
        let request: Request = serde_json::from_value(json!({"v":1,"op":"local_check","id":1,"destination":{"target":"host","port":3000},"source":{"kind":"local","initiator":{"target":"guest","port":0},"top_frame":{"target":"guest","port":3000}}})).unwrap();
        assert!(request.validate().is_err());
    }

    #[test]
    fn duplicate_ids_and_destinations_cannot_override_checked_fields() {
        for raw in [
            r#"{"v":1,"op":"local_connect","policy_revision":1,"id":1,"id":2,"connection":1,"target":"host","port":3000}"#,
            r#"{"v":1,"op":"local_connect","policy_revision":1,"id":1,"connection":1,"target":"guest","target":"host","port":3000}"#,
            r#"{"v":1,"op":"local_check","id":1,"destination":{"target":"guest","port":3000,"port":22},"source":{"kind":"browser_navigation"}}"#,
        ] {
            assert!(serde_json::from_str::<Request>(raw).is_err());
        }
    }
}
