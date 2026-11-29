//! How a session ends: its windows close at once, the stream says goodbye, and the account's
//! status says how it went.

use cm_proto::{ApiError, ErrorCode};

use super::{CLOSE_WAIT, End, QUIT_WAIT, SHUTDOWN_WAIT, Session};
use crate::desktop::native;
use crate::desktop::status::{DesktopStatus, Phase};
use crate::desktop::transport::{Arrival, Reader};

impl Session {
    pub(super) async fn finish(mut self, end: End, reader: &mut Reader) {
        self.cancel_uploads(None);
        let outbox = self.outbox.take();
        if matches!(end, End::Shutdown) {
            // The app is on its way out: its windows and statuses go with it.
            self.engine.report();
            if let Some(outbox) = outbox {
                outbox.close(SHUTDOWN_WAIT).await;
            }
            return;
        }
        // From here on the account opens a new session only once this one is over.
        self.sessions().ending(self.instance, self.number);
        for (_, shown) in std::mem::take(&mut self.windows) {
            native::destroy(&shown.window);
        }
        self.channels.clear();
        if let Some(outbox) = outbox {
            outbox.close(CLOSE_WAIT).await;
        }
        if matches!(end, End::Quit) {
            let ended = async {
                loop {
                    if matches!(reader.next().await, Arrival::Exit(_) | Arrival::Failed(_)) {
                        break;
                    }
                }
            };
            if tokio::time::timeout(QUIT_WAIT, ended).await.is_err() {
                tracing::info!(instance = %self.instance, "Linux did not end the desktop session in time");
            }
        }
        self.engine.report();
        let status = match end {
            End::Failed(error) => DesktopStatus::failed(self.instance, error),
            _ => DesktopStatus::new(self.instance, Phase::Closed),
        };
        self.sessions()
            .finish(&self.app, self.instance, self.number, status);
    }
}

/// Linux stopped reading what the session sends.
pub(super) fn stalled() -> End {
    End::Failed(ApiError::new(
        ErrorCode::Disconnected,
        "Claude Desktop's display in Linux stopped reading",
    ))
}
