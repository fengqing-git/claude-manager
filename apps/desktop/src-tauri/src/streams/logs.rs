//! The daemon's log, for the log viewer: recent lines, then new ones while following. Log
//! text arrives as ArrayBuffers; the end of the stream as `{"exit":…}` or `{"error":…}`.

use cm_client::ConnectOptions;
use cm_proto::{ApiError, ExitStatus, StreamEvent, TailLogs};
use tauri::ipc::{Channel, InvokeResponseBody};
use tokio::sync::mpsc;

use super::{Leave, Registry, send_bytes, send_json};

/// Log viewers the window may have open at once.
const MAX_TAILS: usize = 4;

/// Log tails take no input; closing the queue ends them.
pub(crate) enum Never {}

pub(crate) struct LogTails(Registry<Never>);

impl LogTails {
    pub(crate) fn new() -> Self {
        Self(Registry::new(MAX_TAILS))
    }

    pub(crate) fn open(
        &self,
        owner: &str,
        options: ConnectOptions,
        params: TailLogs,
        channel: Channel<InvokeResponseBody>,
    ) -> Result<u32, ApiError> {
        self.0
            .open(owner, |inputs, _| run(options, params, channel, inputs))
    }

    pub(crate) fn close(&self, owner: &str, handle: u32) {
        self.0.close(owner, handle, Leave::Close);
    }

    pub(crate) fn close_owned_by(&self, owner: &str) -> usize {
        self.0.close_owned_by(owner)
    }
}

async fn run(
    options: ConnectOptions,
    params: TailLogs,
    channel: Channel<InvokeResponseBody>,
    mut inputs: mpsc::Receiver<Never>,
) {
    let mut tail = match cm_client::tail_logs(&options, params.lines, params.follow).await {
        Ok(tail) => tail,
        Err(error) => {
            send_json(&channel, &StreamEvent::Error(error));
            return;
        }
    };
    loop {
        tokio::select! {
            _ = inputs.recv() => {
                // The window closed the viewer.
                let _ = tail.close().await;
                return;
            }
            chunk = tail.next_chunk() => match chunk {
                Some(Ok(text)) => {
                    if !send_bytes(&channel, text.to_vec()) {
                        let _ = tail.close().await;
                        return;
                    }
                }
                Some(Err(error)) => {
                    send_json(&channel, &StreamEvent::Error(error));
                    return;
                }
                None => {
                    send_json(&channel, &StreamEvent::Exit(ExitStatus::Code(0)));
                    return;
                }
            }
        }
    }
}
