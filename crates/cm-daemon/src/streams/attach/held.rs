//! `terminal.attach` with `host`: checked and started as any session, but handed to the chat
//! host, which keeps it running after this client leaves. The client watches it from its
//! start, as the role's first viewer.

use std::sync::Arc;

use cm_model::SessionId;
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, AttachParams, Attached, ChatHostRole, ChatHostSlot, ClientKind, FrameCodec, Response,
    TtySize,
};
use futures::StreamExt;
use tokio_util::codec::Framed;

use super::prepare;
use crate::chat::KeptRecord;
use crate::chat::claims::{gone_on_from, taken_up};
use crate::chat_host::watch::{self, Watching};
use crate::chat_host::{HeldStart, clamp_size, handlers};
use crate::client_knows::ClientKnows;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::instance::SessionOpen;
use crate::streams::send;

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: AttachParams,
    slot: ChatHostSlot,
    client: ClientKind,
    knows: ClientKnows,
) {
    let (mut sink, frames) = framed.split();
    let (host, watching, session_id) = match start(&daemon, params, slot, client).await {
        Ok(started) => started,
        Err(error) => {
            let refused = knows.response(Response::new(id, Err(error)));
            let _ = send(&mut sink, &refused).await;
            return;
        }
    };
    let accepted = serde_json::to_value(Attached { session_id }).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        // The session starts all the same; only this viewer is gone.
        host.viewer_left(watching.role, watching.viewer_id);
        return;
    }
    watch::run(host, watching, sink, frames).await;
}

async fn start(
    daemon: &Daemon,
    params: AttachParams,
    slot: ChatHostSlot,
    client: ClientKind,
) -> Result<(Arc<crate::chat_host::Host>, Watching, SessionId), ApiError> {
    if client != ClientKind::Gui {
        return Err(ApiError::invalid_request("only the app starts held chats"));
    }
    let host = handlers::host(daemon, &slot.id).await?;
    let taken = taken_up(&params.program);
    let read = gone_on_from(&params.program);
    let mut prepared = prepare(daemon, params, client).await?;
    if prepared.instance.id != host.instance {
        return Err(ApiError::invalid_request(
            "the chat host belongs to another account",
        ));
    }
    // Held until the host says which conversation its `claude` takes up, so `chat.start` sees it.
    let claim = match &taken {
        Some(session) => Some(daemon.chat.claim_for_app(host.instance, session).await?),
        None => None,
    };
    if let Some(tty) = &mut prepared.request.tty {
        let size = clamp_size(TtySize {
            cols: tty.cols,
            rows: tty.rows,
        });
        (tty.cols, tty.rows) = (size.cols, size.rows);
    }
    let session_id = SessionId::generate();
    let open = SessionOpen {
        id: session_id,
        request: prepared.request,
        kind: prepared.kind,
        client,
        origin: prepared.origin,
    };
    let held = HeldStart {
        handle: prepared.handle,
        open,
        clipboard: prepared.clipboard,
        sub_session: prepared.sub_session,
        record: read.map(|session| KeptRecord::of(daemon, host.instance, session)),
    };
    let watching = crate::chat_host::start(
        Arc::clone(&host),
        slot.role,
        held,
        daemon.chat_hosts.next_viewer(),
    )?;
    if slot.role == ChatHostRole::Terminal {
        host.lock().launched = taken;
    }
    drop(claim);
    tracing::info!(host = %host.id, session = %session_id, role = ?slot.role, "starting a held session");
    Ok((host, watching, session_id))
}
