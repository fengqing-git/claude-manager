//! Opening the relay socket: TCP and TLS dialled here (no proxy, the bundled roots, HTTP/1.1
//! only), then the WebSocket upgrade with the member's access token. What the relay answers
//! instead of upgrading is read into a [`ConnectError`] for the link to act on.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::error::ProtocolError;
use tokio_tungstenite::tungstenite::http::{HeaderValue, header};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{self, Error as WsError};
use url::Url;
use zeroize::Zeroizing;

use super::frame::MAX_FRAME;

/// The WebSocket subprotocol the relay requires.
pub(crate) const PROTOCOL: &str = "cm-relay.1";
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
const UPGRADE_TIMEOUT: Duration = Duration::from_secs(10);
/// Room for one frame of the relay with WebSocket's own header.
const MESSAGE_LIMIT: usize = MAX_FRAME + 64;

pub(crate) trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

pub(crate) type BoxedStream = Box<dyn Stream>;
pub(crate) type RelaySocket = WebSocketStream<BoxedStream>;

/// The bytes under the WebSocket; tests hand over one end of an in-memory pipe.
#[async_trait]
pub(crate) trait Transport: Send + Sync {
    /// A stream to `url`'s host and port, TLS included for `wss`.
    async fn open(&self, url: &Url) -> io::Result<BoxedStream>;
}

/// Who connects: the access token and this computer's device id at the server.
pub(crate) struct Credentials<'a> {
    pub(crate) token: &'a Zeroizing<String>,
    pub(crate) device: &'a str,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ConnectError {
    /// The network, TLS, a time limit, or a connection cut while the socket was opening.
    #[error("the relay could not be reached")]
    Unreachable(#[source] io::Error),
    /// An HTTP answer other than the upgrade. `code` is the server's error code.
    #[error("the relay answered HTTP {status}")]
    Refused {
        status: u16,
        code: Option<String>,
        retry_after: Option<Duration>,
    },
    /// What was answered is no upgrade of WebSocket's, as with a wrong subprotocol.
    #[error("the relay's upgrade was not valid")]
    Protocol(#[source] WsError),
}

/// Dials the account server's host itself with rustls and the bundled Mozilla roots.
pub(crate) struct Direct {
    tls: TlsConnector,
}

impl Direct {
    pub(crate) fn new() -> Result<Self, tokio_rustls::rustls::Error> {
        let mut roots = RootCertStore::empty();
        for certificate in webpki_root_certs::TLS_SERVER_ROOT_CERTS {
            // A root this version of rustls cannot read is one fewer to trust, never more.
            let _ = roots.add(certificate.clone());
        }
        let provider = tokio_rustls::rustls::crypto::aws_lc_rs::default_provider();
        let mut config = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots)
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Ok(Self {
            tls: TlsConnector::from(Arc::new(config)),
        })
    }
}

#[async_trait]
impl Transport for Direct {
    async fn open(&self, url: &Url) -> io::Result<BoxedStream> {
        let host = url
            .host_str()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no host"))?;
        let port = url
            .port_or_known_default()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no port"))?;
        // `[::1]` comes with its brackets; the resolver wants the address alone.
        let bare = host.trim_start_matches('[').trim_end_matches(']');
        let tcp = TcpStream::connect((bare, port)).await?;
        tcp.set_nodelay(true)?;
        if url.scheme() == "ws" {
            return Ok(Box::new(tcp));
        }
        let name = ServerName::try_from(bare.to_owned())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        Ok(Box::new(self.tls.connect(name, tcp).await?))
    }
}

/// For a build whose TLS could not be set up: nothing connects.
pub(crate) struct Refusing;

#[async_trait]
impl Transport for Refusing {
    async fn open(&self, _url: &Url) -> io::Result<BoxedStream> {
        Err(io::Error::other("TLS is not available"))
    }
}

/// The relay's address on the account server `server`: its origin with `ws` for `http` and
/// `wss` for `https`.
pub(crate) fn relay_url(server: &Url) -> Option<Url> {
    let scheme = match server.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => return None,
    };
    let mut url = Url::parse(&server.origin().ascii_serialization()).ok()?;
    url.set_scheme(scheme).ok()?;
    url.set_path("/v1/relay");
    Some(url)
}

pub(crate) async fn connect(
    transport: &dyn Transport,
    url: &Url,
    credentials: Credentials<'_>,
) -> Result<RelaySocket, ConnectError> {
    let request = upgrade_request(url, &credentials)?;
    let stream = tokio::time::timeout(OPEN_TIMEOUT, transport.open(url))
        .await
        .map_err(|_| ConnectError::Unreachable(io::ErrorKind::TimedOut.into()))?
        .map_err(ConnectError::Unreachable)?;
    let config = WebSocketConfig::default()
        .max_message_size(Some(MESSAGE_LIMIT))
        .max_frame_size(Some(MESSAGE_LIMIT));
    let upgraded = tokio::time::timeout(
        UPGRADE_TIMEOUT,
        tokio_tungstenite::client_async_with_config(request, stream, Some(config)),
    )
    .await
    .map_err(|_| ConnectError::Unreachable(io::ErrorKind::TimedOut.into()))?;
    match upgraded {
        Ok((socket, response)) => {
            let chosen = response.headers().get(header::SEC_WEBSOCKET_PROTOCOL);
            if chosen.and_then(|value| value.to_str().ok()) != Some(PROTOCOL) {
                return Err(ConnectError::Protocol(WsError::Protocol(
                    ProtocolError::SecWebSocketSubProtocolError(
                        tungstenite::error::SubProtocolError::NoSubProtocol,
                    ),
                )));
            }
            Ok(socket)
        }
        Err(WsError::Http(response)) => Err(refused(&response)),
        Err(WsError::Io(error)) => Err(ConnectError::Unreachable(error)),
        Err(WsError::Tls(error)) => Err(ConnectError::Unreachable(io::Error::other(error))),
        Err(
            WsError::Protocol(ProtocolError::HandshakeIncomplete)
            | WsError::ConnectionClosed
            | WsError::AlreadyClosed,
        ) => Err(ConnectError::Unreachable(
            io::ErrorKind::UnexpectedEof.into(),
        )),
        Err(other) => Err(ConnectError::Protocol(other)),
    }
}

fn upgrade_request(
    url: &Url,
    credentials: &Credentials<'_>,
) -> Result<tungstenite::handshake::client::Request, ConnectError> {
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(ConnectError::Protocol)?;
    let header = |value: &str| {
        HeaderValue::from_str(value).map_err(|error| ConnectError::Protocol(error.into()))
    };
    let mut authorization = header(&format!("Bearer {}", credentials.token.as_str()))?;
    authorization.set_sensitive(true);
    let headers = request.headers_mut();
    headers.insert(header::AUTHORIZATION, authorization);
    headers.insert(header::SEC_WEBSOCKET_PROTOCOL, header(PROTOCOL)?);
    headers.insert("X-CM-App-Version", header(cm_proto::VERSION)?);
    headers.insert("X-CM-Platform", header(platform())?);
    headers.insert("X-CM-Device", header(credentials.device)?);
    Ok(request)
}

const fn platform() -> &'static str {
    if cfg!(windows) { "windows" } else { "macos" }
}

/// The server's error code and how long it asks to wait, from its JSON error and `Retry-After`.
fn refused(response: &tungstenite::http::Response<Option<Vec<u8>>>) -> ConnectError {
    let body = response
        .body()
        .as_deref()
        .and_then(|body| serde_json::from_slice::<serde_json::Value>(body).ok());
    let error = body.as_ref().and_then(|body| body.get("error"));
    let code = error
        .and_then(|error| error.get("code"))
        .and_then(serde_json::Value::as_str)
        .filter(|code| code.len() <= 64 && code.bytes().all(|byte| byte.is_ascii_graphic()))
        .map(str::to_owned);
    let from_header = response
        .headers()
        .get(header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok());
    let from_params = error
        .and_then(|error| error.get("params"))
        .and_then(|params| params.get("retryAfter"))
        .and_then(|value| match value {
            serde_json::Value::String(text) => text.parse::<u64>().ok(),
            other => other.as_u64(),
        });
    ConnectError::Refused {
        status: response.status().as_u16(),
        code,
        retry_after: from_header
            .or(from_params)
            .map(|seconds| Duration::from_secs(seconds.min(3600))),
    }
}

#[cfg(test)]
#[path = "connect_tests.rs"]
mod tests;
