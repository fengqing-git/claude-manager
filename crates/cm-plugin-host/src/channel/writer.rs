//! Writes the plugin's side of the channel: the hello, then, once the daemon has welcomed it,
//! everything else in order: nothing but the hello goes before the welcome.

use cm_plugin_channel::FrameCodec;
use futures::SinkExt;
use tokio::io::AsyncWrite;
use tokio::sync::{mpsc, oneshot};
use tokio_util::codec::FramedWrite;

use super::Outgoing;

pub(crate) async fn write(
    mut outgoing: mpsc::UnboundedReceiver<Outgoing>,
    welcomed: oneshot::Receiver<()>,
    output: impl AsyncWrite + Unpin,
) -> std::io::Result<()> {
    let mut sink = FramedWrite::new(output, FrameCodec::new());
    let mut held = Vec::new();
    // The hello is the first message sent.
    loop {
        match outgoing.recv().await {
            None => return Ok(()),
            Some(Outgoing::Frame(hello)) => {
                sink.send(hello).await.map_err(std::io::Error::other)?;
                break;
            }
            Some(flush) => held.push(flush),
        }
    }
    if welcomed.await.is_err() {
        // Never welcomed: the daemon closed the channel or broke the protocol.
        return Ok(());
    }
    let mut next = held.into_iter();
    loop {
        let item = match next.next() {
            Some(item) => item,
            None => match outgoing.recv().await {
                Some(item) => item,
                None => return Ok(()),
            },
        };
        match item {
            Outgoing::Frame(frame) => {
                sink.send(frame).await.map_err(std::io::Error::other)?;
            }
            Outgoing::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}
