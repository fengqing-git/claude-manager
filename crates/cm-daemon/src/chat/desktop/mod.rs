//! What only the desktop shows (`chat.desktop` and the stream's `desktop` frame): the engine's
//! `chat_desktop()`, in the contract's shape and bounds already, pushed whole when it changed
//! and at most four times a second.

use std::time::Duration;

use cm_proto::ApiError;
use cm_proto::chat::ChatRef;
use cm_proto::chat::desktop::ChatDesktop;
use cm_proto::chat::limits::DESKTOP_PUSHES_PER_SECOND;
use tokio::time::Instant;

use super::queue::{ChatPush, Outbox};
use super::service::{ChatService, Live, gone};
use super::viewers::Viewer;

const EVERY: Duration = Duration::from_millis(1000 / DESKTOP_PUSHES_PER_SECOND as u64);
/// While only the streamed text's length changes.
const STREAMING_EVERY: Duration = Duration::from_secs(1);

impl ChatService {
    /// `chat.desktop`: for the desktop only.
    pub(crate) async fn desktop(
        &self,
        viewer: &Viewer,
        chat: &ChatRef,
    ) -> Result<ChatDesktop, ApiError> {
        if !viewer.is_desktop() {
            return Err(super::unsupported());
        }
        let live = self.live(chat)?;
        live.runner.desktop().await.map_err(gone)
    }
}

/// When a viewer is pushed the desktop's state.
pub(super) struct DesktopFeed {
    wanted: bool,
    last: Option<ChatDesktop>,
    pushed_at: Option<Instant>,
    due: Option<Instant>,
}

impl DesktopFeed {
    pub(super) fn new(wanted: bool) -> Self {
        Self {
            wanted,
            last: None,
            pushed_at: None,
            due: None,
        }
    }

    pub(super) fn changed(&mut self, now: Instant) {
        if self.wanted && self.due.is_none() {
            self.due = Some(self.pushed_at.map_or(now, |at| now.max(at + EVERY)));
        }
    }

    pub(super) fn due(&self) -> Option<Instant> {
        self.due
    }

    /// Pushes the state when it changed; while only the streamed text's length moves, at most
    /// once a second.
    pub(super) async fn push(&mut self, live: &Live, outbox: &Outbox) {
        self.due = None;
        let Ok(desktop) = live.runner.desktop().await else {
            return;
        };
        let now = Instant::now();
        if let Some(last) = &self.last {
            if *last == desktop {
                return;
            }
            let streaming_due = self
                .pushed_at
                .map(|at| at + STREAMING_EVERY)
                .filter(|at| *at > now);
            if let Some(at) = streaming_due
                && only_streaming(last, &desktop)
            {
                self.due = Some(at);
                return;
            }
        }
        self.pushed_at = Some(now);
        outbox.send(ChatPush::Desktop(Box::new(desktop.clone())));
        self.last = Some(desktop);
    }
}

fn only_streaming(last: &ChatDesktop, now: &ChatDesktop) -> bool {
    last.stream_chars != now.stream_chars
        && *last
            == ChatDesktop {
                stream_chars: last.stream_chars,
                ..now.clone()
            }
}
