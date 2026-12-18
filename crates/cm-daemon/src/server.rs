//! The listening socket: same-user check, handshake, and routing to request or stream
//! handling.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_platform::ipc::{Listener as IpcListener, Stream as IpcStream};
use cm_proto::method::{self, Method};
use cm_proto::{
    ClientHello, Frame, FrameCodec, HANDSHAKE_TIMEOUT, Hello, Mismatch, PROTOCOL_VERSION, Request,
    Response, ServerHello, ShutdownParams, VERSION, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio_util::codec::Framed;
use tokio_util::task::TaskTracker;

use crate::daemon::Daemon;
use crate::errors::Chain;
use crate::handlers::system;
use crate::origin::Origin;
use crate::{connection, streams};

/// Pause after a failed accept, such as when out of file descriptors.
const ACCEPT_BACKOFF: Duration = Duration::from_millis(100);

/// Listens on the socket, readable and writable by this user only.
pub(crate) fn bind(path: &Path) -> io::Result<IpcListener> {
    IpcListener::bind(path)
}

pub(crate) async fn accept(daemon: Arc<Daemon>, listener: IpcListener, connections: TaskTracker) {
    loop {
        let accepted = tokio::select! {
            () = daemon.shutdown.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok(stream) => {
                connections.spawn(handle(Arc::clone(&daemon), stream, Origin::Local));
            }
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "could not accept a connection");
                tokio::time::sleep(ACCEPT_BACKOFF).await;
            }
        }
    }
}

/// Serves one connection, which came in at `origin`, until either side ends it.
pub(crate) async fn handle(daemon: Arc<Daemon>, stream: IpcStream, origin: Origin) {
    let mut framed = Framed::new(stream, FrameCodec::new());
    let hello =
        match tokio::time::timeout(HANDSHAKE_TIMEOUT, receive::<ClientHello>(&mut framed)).await {
            Ok(Some(ClientHello::Hello(hello))) => hello,
            Ok(None) | Err(_) => {
                tracing::debug!("a client did not complete the handshake");
                return;
            }
        };
    if hello.protocol != PROTOCOL_VERSION {
        // Stopping this daemon, all that is left to such a client, is for this computer alone.
        if origin.is_local() {
            mismatch(&daemon, framed, &hello).await;
        } else {
            tracing::info!(
                client_protocol = hello.protocol,
                "a granted session speaks another protocol version"
            );
        }
        return;
    }
    let outdated = daemon.is_outdated();
    if outdated {
        tracing::info!(client = ?hello.client, "an update replaced this daemon's program");
    }
    let welcome = ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: VERSION.to_owned(),
        pid: std::process::id(),
        profile: daemon.profile(),
        language: daemon.language(),
        outdated,
        busy: daemon.is_busy(),
        login: cm_platform::login_session(),
    });
    if !transmit(&mut framed, &welcome).await {
        return;
    }
    origin.greeted();
    let first = tokio::select! {
        () = daemon.closing.cancelled() => return,
        request = receive::<Request>(&mut framed) => request,
    };
    let Some(first) = first else {
        return;
    };
    if method::is_stream_method(&first.method) {
        streams::serve(daemon, framed, first, hello.client, &origin).await;
    } else {
        connection::serve(daemon, framed, first, hello, &origin).await;
    }
}

/// Tells an incompatible client what we are. Its only option is asking us to shut down, so
/// that it can start a daemon of its own version.
async fn mismatch(daemon: &Daemon, mut framed: Framed<IpcStream, FrameCodec>, hello: &Hello) {
    tracing::info!(client_protocol = hello.protocol, client_version = %hello.version, "a client speaks another protocol version");
    let reply = ServerHello::Mismatch(Mismatch {
        protocol: PROTOCOL_VERSION,
        daemon_version: VERSION.to_owned(),
        busy: daemon.is_busy(),
    });
    if !transmit(&mut framed, &reply).await {
        return;
    }
    let Ok(Some(request)) =
        tokio::time::timeout(HANDSHAKE_TIMEOUT, receive::<Request>(&mut framed)).await
    else {
        return;
    };
    if request.method != method::SystemShutdown::NAME {
        return;
    }
    let params: ShutdownParams = match serde_json::from_value(request.params) {
        Ok(params) => params,
        Err(error) => {
            tracing::debug!(error = %Chain(&error), "unreadable shutdown parameters from an incompatible client");
            ShutdownParams::default()
        }
    };
    let result = system::check_shutdown(daemon, &params);
    let is_accepted = result.is_ok();
    transmit(
        &mut framed,
        &Response::new(request.id, result.map(|()| Value::Null)),
    )
    .await;
    if is_accepted {
        tracing::info!("shutting down for a client of another version");
        daemon.shutdown.cancel();
    }
}

async fn receive<T: DeserializeOwned>(framed: &mut Framed<IpcStream, FrameCodec>) -> Option<T> {
    match framed.next().await? {
        Ok(frame) => match frame.decode_control::<T>()? {
            Ok(message) => Some(message),
            Err(error) => {
                tracing::debug!(error = %Chain(&error), "unreadable message from a client");
                None
            }
        },
        Err(error) => {
            tracing::debug!(error = %Chain(&error), "a client connection failed");
            None
        }
    }
}

async fn transmit(framed: &mut Framed<IpcStream, FrameCodec>, message: &impl Serialize) -> bool {
    let frame = match Frame::control(message) {
        Ok(frame) => frame,
        Err(error) => {
            tracing::error!(error = %Chain(&error), "could not encode a message");
            return false;
        }
    };
    framed.send(frame).await.is_ok()
}
