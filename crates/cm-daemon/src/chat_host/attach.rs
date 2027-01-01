//! `chatHost.attach`: watching a held session again. It never starts an account: a host that
//! ended, whose account is gone, or that nobody knows is refused.

use std::sync::Arc;

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{ApiError, AttachChatHost, ChatHostAttached, ClientKind, FrameCodec, Response};
use futures::StreamExt;
use tokio_util::codec::Framed;

use super::handlers;
use super::host::Host;
use super::watch::{self, Watching};
use crate::client_knows::ClientKnows;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::streams::send;

pub(crate) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: AttachChatHost,
    client: ClientKind,
    knows: ClientKnows,
) {
    let (mut sink, frames) = framed.split();
    let (host, watching) = match register(&daemon, params, client, knows).await {
        Ok(registered) => registered,
        Err(error) => {
            let refused = knows.response(Response::new(id, Err(error)));
            let _ = send(&mut sink, &refused).await;
            return;
        }
    };
    let accepted = serde_json::to_value(ChatHostAttached {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        host.viewer_left(watching.role, watching.viewer_id);
        return;
    }
    {
        let (daemon, host) = (Arc::clone(&daemon), Arc::clone(&host));
        tokio::spawn(async move { handlers::touched(&daemon, &host).await });
    }
    watch::run(host, watching, sink, frames).await;
}

async fn register(
    daemon: &Daemon,
    params: AttachChatHost,
    client: ClientKind,
    knows: ClientKnows,
) -> Result<(Arc<Host>, Watching), ApiError> {
    if client != ClientKind::Gui {
        return Err(ApiError::invalid_request("only the app watches held chats"));
    }
    let host = handlers::host(daemon, &params.host).await?;
    knows.require(host.provider)?;
    let watching = host.watch(params.role, params.after, daemon.chat_hosts.next_viewer())?;
    Ok((host, watching))
}
