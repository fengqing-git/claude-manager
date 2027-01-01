//! Stream connections: after its single request succeeds, the connection carries one terminal
//! session (or a window watching a held one again), one log tail, one SSH connection into an
//! account's Linux, or the windows of Claude Desktop there.

pub(crate) mod attach;
pub(crate) mod desktop;
mod logs;
mod ssh;
mod team_task;

use std::sync::Arc;

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::method::StreamCall;
use cm_proto::{Frame, FrameCodec, FrameError, Hello, Request, Response};
use futures::{Sink, SinkExt};
use serde::Serialize;
use tokio_util::codec::Framed;

use crate::client_knows::ClientKnows;
use crate::daemon::Daemon;
use crate::dispatch::decode_error;
use crate::errors::Chain;
use crate::origin::Origin;
use crate::plugins::grants::Passage;

pub(crate) async fn serve(
    daemon: Arc<Daemon>,
    mut framed: Framed<IpcStream, FrameCodec>,
    request: Request,
    hello: &Hello,
    origin: &Origin,
) {
    let client = hello.client;
    let knows = ClientKnows::of(hello);
    match origin.passage(&request) {
        Passage::Open => {}
        Passage::Refused(error) => {
            let _ = send(&mut framed, &Response::new(request.id, Err(error))).await;
            return;
        }
        Passage::Over => return,
    }
    if let Err(error) = crate::chat::handlers::check_shape(&request.method, &request.params) {
        let _ = send(&mut framed, &Response::new(request.id, Err(error))).await;
        return;
    }
    match StreamCall::decode(&request.method, request.params) {
        Ok(StreamCall::TerminalAttach(params)) => {
            attach::serve(daemon, framed, request.id, params, client, knows).await;
        }
        Ok(StreamCall::ChatHostAttach(params)) => {
            crate::chat_host::attach::serve(daemon, framed, request.id, params, client, knows)
                .await;
        }
        Ok(StreamCall::LogsTail(params)) => logs::serve(daemon, framed, request.id, params).await,
        Ok(StreamCall::SshConnect(params)) => ssh::serve(daemon, framed, request.id, params).await,
        Ok(StreamCall::DesktopOpen(params)) => {
            desktop::serve(daemon, framed, request.id, params).await;
        }
        Ok(StreamCall::TeamTaskToolsStream(params)) => {
            team_task::serve(daemon, framed, request.id, params).await;
        }
        Ok(StreamCall::ChatWatch(params)) => {
            crate::chat::stream::serve(daemon, framed, request.id, params, client, knows).await;
        }
        Ok(StreamCall::SshServerTerminal(params)) => {
            crate::ssh_servers::serve_terminal(
                Arc::clone(&daemon.ssh_servers),
                framed,
                request.id,
                params,
            )
            .await;
        }
        Ok(StreamCall::PluginLinkedWindow(target)) => {
            crate::plugins::windows::stream::serve(daemon, framed, request.id, target).await;
        }
        Err(error) => {
            let response = Response::new(request.id, Err(decode_error(error)));
            let _ = send(&mut framed, &response).await;
        }
    }
}

/// Writes one control message.
pub(crate) async fn send<S>(sink: &mut S, message: &impl Serialize) -> Result<(), FrameError>
where
    S: Sink<Frame, Error = FrameError> + Unpin,
{
    let frame = Frame::control(message).map_err(|error| {
        tracing::error!(error = %Chain(&error), "could not encode a stream message");
        FrameError::Io(std::io::Error::other(error))
    })?;
    sink.send(frame).await
}
