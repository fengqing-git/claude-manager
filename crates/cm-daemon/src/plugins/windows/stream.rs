//! `plugin.linkedWindow`: the app's program that shows a linked window takes it over, and its
//! connection stands for the window from then on.

use std::sync::Arc;

use cm_platform::ipc::{self, Stream as IpcStream};
use cm_plugin_channel::official::windows::WindowEnd;
use cm_proto::{ApiError, FrameCodec, LinkedWindowTarget, Response, StreamCommand};
use futures::StreamExt;
use tokio_util::codec::Framed;

use super::Windows;
use super::linked::Taken;
use crate::daemon::Daemon;
use crate::streams::send;

pub(crate) async fn serve(
    daemon: Arc<Daemon>,
    mut framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    target: LinkedWindowTarget,
) {
    let windows = Arc::clone(daemon.plugins.windows());
    let taken = match take(&daemon, &windows, framed.get_ref(), &target.id).await {
        Ok(taken) => taken,
        Err(error) => {
            let _ = send(&mut framed, &Response::new(id, Err(error))).await;
            return;
        }
    };
    let answer = serde_json::to_value(&taken.window)
        .map_err(|error| ApiError::internal(format!("could not encode the window: {error}")));
    let reason = if send(&mut framed, &Response::new(id, answer)).await.is_ok() {
        tokio::select! {
            biased;
            // Whoever ended it has settled the rest.
            () = taken.ending.cancelled() => return,
            () = daemon.closing.cancelled() => return,
            reason = last_words(&mut framed) => reason,
        }
    } else {
        WindowEnd::Lost
    };
    windows.linked_gone(&target.id, reason);
}

/// Only for the app's own program: any other finds no such window.
async fn take(
    daemon: &Daemon,
    windows: &Windows,
    stream: &IpcStream,
    id: &str,
) -> Result<Taken, ApiError> {
    let unknown = || ApiError::not_found("linked window", id);
    let pid = ipc::peer_process_id(stream).map_err(|_| unknown())?;
    let profile = daemon.paths.profile();
    let is_app = tokio::task::spawn_blocking(move || cm_platform::is_app_process(pid, profile))
        .await
        .is_ok_and(|judged| judged.unwrap_or(false));
    if !is_app {
        tracing::warn!(
            pid,
            "a program that is not the app asked for a linked window"
        );
        return Err(unknown());
    }
    windows.take(id, pid).ok_or_else(unknown)
}

/// How the program let go of the window: it says `close` when the person closed it.
async fn last_words(framed: &mut Framed<IpcStream, FrameCodec>) -> WindowEnd {
    while let Some(Ok(frame)) = framed.next().await {
        if let Some(Ok(StreamCommand::Close {})) = frame.decode_control::<StreamCommand>() {
            return WindowEnd::ByPerson;
        }
    }
    WindowEnd::Lost
}
