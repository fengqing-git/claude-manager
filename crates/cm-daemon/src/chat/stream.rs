//! `chat.watch`: one stream is one viewer, a window place of the app. It registers when the
//! stream opens and leaves when the stream ends: `close`, the connection lost (a window
//! reloading), falling behind (`lagged`) or the conversation's runner gone. Everything after the
//! answer is a CONTROL frame (`ChatWatchEvent`); the client sends only `close`.

use std::sync::Arc;

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::chat::ViewerRequest;
use cm_proto::{
    ApiError, ChatWatchEvent, ChatWatching, ClientKind, Frame, FrameCodec, Response, StreamCommand,
    WatchChat,
};
use futures::StreamExt;
use tokio_util::codec::Framed;

use super::handlers::{check, offered};
use super::queue::ChatPush;
use super::viewers::{Viewer, next_number};
use crate::client_knows::ClientKnows;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::streams::send;

pub(crate) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: WatchChat,
    client: ClientKind,
    knows: ClientKnows,
) {
    let (mut sink, mut frames) = framed.split();
    let mut watch = match open(&daemon, params, client, knows).await {
        Ok(watch) => watch,
        Err(error) => {
            let refused = knows.response(Response::new(id, Err(error)));
            let _ = send(&mut sink, &refused).await;
            return;
        }
    };
    let accepted = serde_json::to_value(ChatWatching {
        viewer: watch.viewer.clone(),
    })
    .map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    let opened = ChatWatchEvent::Opened(watch.opened.clone());
    if send(&mut sink, &opened).await.is_err() {
        return;
    }
    loop {
        tokio::select! {
            push = watch.next() => {
                let Some(push) = push else { return };
                let is_last = matches!(push, ChatPush::Lagged { .. });
                if send(&mut sink, &frame(push)).await.is_err() || is_last {
                    return;
                }
            }
            frame = frames.next() => match frame {
                Some(Ok(Frame::Control(json))) => {
                    if let Ok(StreamCommand::Close {}) = serde_json::from_slice(&json) {
                        return;
                    }
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return,
            },
        }
    }
}

async fn open(
    daemon: &Arc<Daemon>,
    params: WatchChat,
    client: ClientKind,
    knows: ClientKnows,
) -> Result<super::Watch, ApiError> {
    if client != ClientKind::Gui {
        return Err(ApiError::invalid_request(
            "only the app watches conversations",
        ));
    }
    params
        .validate()
        .map_err(|error| super::handlers::invalid(&error))?;
    check(params.open().validate())?;
    if knows != ClientKnows::ALL {
        knows.require(daemon.chat.provider_of_chat(&params.chat).await)?;
    }
    let viewer = Viewer::window(
        &params.viewer.window,
        params.viewer.place,
        next_number(),
        offered(client),
    );
    daemon.chat.open(viewer, params.open()).await
}

pub(crate) fn frame(push: ChatPush) -> ChatWatchEvent {
    match push {
        ChatPush::Opened(opened) => ChatWatchEvent::Opened(opened),
        ChatPush::Events(batch) => ChatWatchEvent::Events(batch),
        ChatPush::Desktop(desktop) => ChatWatchEvent::Desktop(desktop),
        ChatPush::AppRequest(request) => ChatWatchEvent::AppRequest(request),
        ChatPush::Followed { chat } => ChatWatchEvent::Followed { chat },
        ChatPush::Lagged { next } => ChatWatchEvent::Lagged { next },
    }
}
