//! Reads what the daemon sends: the welcome first, then answers, events and invokes.

use std::sync::Arc;

use cm_plugin_channel::{FrameCodec, FrameError, FromDaemon, Invoke, MessageError, PROTOCOL};
use futures::StreamExt;
use thiserror::Error;
use tokio::io::AsyncRead;
use tokio::sync::{mpsc, oneshot};
use tokio_util::codec::FramedRead;

use super::Channel;

#[derive(Debug, Error)]
pub(crate) enum ReadError {
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error(transparent)]
    Message(#[from] MessageError),
    #[error("the daemon broke the protocol: {0}")]
    Protocol(&'static str),
}

/// Reads until the daemon closes the channel. `welcomed` fires when the daemon accepts the
/// hello; invokes go to `invokes`. When it returns, calls fail and streams end.
pub(crate) async fn read(
    channel: Arc<Channel>,
    input: impl AsyncRead + Unpin,
    welcomed: oneshot::Sender<()>,
    invokes: mpsc::UnboundedSender<Invoke>,
) -> Result<(), ReadError> {
    let result = serve(&channel, input, welcomed, &invokes).await;
    channel.close();
    result
}

async fn serve(
    channel: &Channel,
    input: impl AsyncRead + Unpin,
    welcomed: oneshot::Sender<()>,
    invokes: &mpsc::UnboundedSender<Invoke>,
) -> Result<(), ReadError> {
    let mut frames = FramedRead::new(input, FrameCodec::new());
    let Some(first) = frames.next().await else {
        return Ok(());
    };
    match FromDaemon::from_frame(&first?)? {
        FromDaemon::Welcome(welcome) if welcome.protocol == PROTOCOL => {}
        FromDaemon::Welcome(_) => return Err(ReadError::Protocol("another protocol version")),
        _ => return Err(ReadError::Protocol("a message before the welcome")),
    }
    let _ = welcomed.send(());
    while let Some(frame) = frames.next().await {
        match FromDaemon::from_frame(&frame?)? {
            FromDaemon::Result(result) => channel.answered(result),
            FromDaemon::Event(event) => channel.event(event),
            FromDaemon::Unsubscribe(ended) => channel.ended(ended.subscription),
            FromDaemon::Invoke(invoke) => {
                if !channel.invoked(invoke.id) {
                    return Err(ReadError::Protocol("an invoke id that is still open"));
                }
                if invokes.send(invoke).is_err() {
                    return Ok(());
                }
            }
            FromDaemon::Welcome(_) => return Err(ReadError::Protocol("a second welcome")),
            FromDaemon::Extension(_) => {
                return Err(ReadError::Protocol("an extension frame nobody agreed to"));
            }
        }
    }
    Ok(())
}
