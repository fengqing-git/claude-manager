//! Opening a connection: transport to the first hop, then SSH over each hop in turn (a jump
//! hop's successor runs over a `direct-tcpip` channel on it).

mod auth;
pub(crate) mod config;
pub(crate) mod handler;
mod read_ahead;
mod socks5;
mod tcp;

use std::sync::Arc;
use std::time::Instant;

use russh::client;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::connection::{Connection, Inner, ServerInfo};
use crate::error::Error;
use crate::keys::HostKey;
use crate::load::Load;
use crate::route::{ConnectOptions, Hop, HostKeyCheck, Route, Transport};

use self::handler::ClientHandler;
use self::tcp::connect_error;

/// More jump hosts than this is a configuration mistake (the daemon allows 4).
const MAX_HOPS: usize = 8;

pub(crate) async fn open(
    route: &Route,
    options: &ConnectOptions,
) -> Result<(Connection, ServerInfo), Error> {
    let started = Instant::now();
    let Some(first) = route.hops.first() else {
        return Err(connect_error("", "the route has no hosts"));
    };
    if route.hops.len() > MAX_HOPS {
        return Err(connect_error(&first.host, "too many jump hosts"));
    }
    let (mut connection, mut host_key) = match &route.transport {
        Transport::Direct => {
            let stream = timed(options, tcp::connect(&first.host, first.port)).await?;
            handshake(stream, first, options, Vec::new(), None).await?
        }
        Transport::Socks5 {
            host,
            port,
            credentials,
            hold,
        } => {
            let stream = timed(options, async {
                let mut stream = tcp::connect(host, *port)
                    .await
                    .map_err(|error| match error {
                        Error::Connect { detail, .. } => Error::Proxy {
                            detail: format!("could not reach the proxy: {detail}"),
                        },
                        other => other,
                    })?;
                socks5::handshake(&mut stream, &first.host, first.port, credentials.as_ref())
                    .await?;
                Ok(stream)
            })
            .await?;
            handshake(stream, first, options, Vec::new(), hold.clone()).await?
        }
    };
    for hop in &route.hops[1..] {
        let stream = timed(options, connection.direct_tcpip(&hop.host, hop.port))
            .await
            .map_err(|error| match error {
                Error::Channel { detail } => connect_error(
                    &hop.host,
                    format!("the jump host could not connect: {detail}"),
                ),
                other => other,
            })?;
        (connection, host_key) = handshake(stream, hop, options, vec![connection], None).await?;
    }
    let info = ServerInfo {
        server_version: connection.server_version().to_owned(),
        host_key,
        // Settled by `Connection::open`, which may need a command to tell.
        platform: crate::Platform::Unix,
        elapsed: started.elapsed(),
    };
    Ok((connection, info))
}

async fn timed<T>(
    options: &ConnectOptions,
    future: impl Future<Output = Result<T, Error>>,
) -> Result<T, Error> {
    tokio::time::timeout(options.connect_timeout, future)
        .await
        .map_err(|_| Error::Timeout { stage: "connect" })?
}

/// SSH over `stream`: key exchange, host key check, sign-in.
async fn handshake<S>(
    stream: S,
    hop: &Hop,
    options: &ConnectOptions,
    jumps: Vec<Connection>,
    hold: Option<Arc<dyn std::any::Any + Send + Sync>>,
) -> Result<(Connection, HostKey), Error>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (handler, learned) = ClientHandler::new(hop.host_key.clone());
    let config = Arc::new(config::client_config(options));
    let stream = read_ahead::read_ahead(stream);
    let connecting = tokio::time::timeout(
        options.handshake_timeout,
        client::connect_stream(config, stream, handler),
    )
    .await
    .map_err(|_| Error::Timeout { stage: "handshake" })?;
    let presented = learned
        .lock()
        .ok()
        .and_then(|learned| learned.presented.clone());
    let mut handle = match connecting {
        Ok(handle) => handle,
        Err(error) => return Err(handshake_error(hop, presented, error)),
    };
    let Some(presented) = presented else {
        return Err(connect_error(&hop.host, "the server presented no host key"));
    };
    tokio::time::timeout(options.handshake_timeout, auth::sign_in(&mut handle, hop))
        .await
        .map_err(|_| Error::Timeout { stage: "sign-in" })??;
    let (server_version, cipher) = learned
        .lock()
        .map(|learned| (learned.server_version.clone(), learned.cipher.clone()))
        .unwrap_or_default();
    tracing::debug!(host = %hop.host, %cipher, "signed in");
    let connection = Connection::from_inner(Inner {
        handle,
        load: Load::new(),
        server_version,
        cipher,
        _jumps: jumps,
        _hold: hold,
        tools: tokio::sync::OnceCell::new(),
        platform: std::sync::OnceLock::new(),
        spare: std::sync::Mutex::new(None),
        is_refilling: std::sync::atomic::AtomicBool::new(false),
    });
    Ok((connection, presented))
}

fn handshake_error(hop: &Hop, presented: Option<HostKey>, error: russh::Error) -> Error {
    match (&hop.host_key, presented) {
        (HostKeyCheck::Unknown, Some(presented)) => Error::HostKeyUnknown { presented },
        (HostKeyCheck::Expect(expected), Some(presented)) if expected != &presented => {
            Error::HostKeyChanged {
                presented,
                expected: expected.clone(),
            }
        }
        _ => match Error::from(error) {
            Error::Protocol(error) => connect_error(&hop.host, error.to_string()),
            Error::Io(error) => connect_error(&hop.host, error.to_string()),
            Error::Closed => connect_error(&hop.host, "the server closed the connection"),
            other => other,
        },
    }
}
