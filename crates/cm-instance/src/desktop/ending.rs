//! Claude Desktop's sessions on one running Linux, so that a graceful stop can end them the
//! way closing their windows does before Linux powers off: their input ends, and the display
//! program stops Claude Desktop (SIGTERM, SIGKILL after 5 s), cleans up and exits. Left to
//! the poweroff instead, whatever in Claude Desktop does not stop at once holds up Linux's
//! shutdown until the stop is forced.

use std::time::Duration;

use cm_guest::SessionInput;
use parking_lot::Mutex;
use tokio_util::sync::{CancellationToken, DropGuard};

/// How long a stop waits for Claude Desktop's sessions to end: the display program's 5 s
/// before it kills what is left, its cleanup, and a slower Linux.
pub(crate) const DESKTOP_END_LIMIT: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct OpenDesktops {
    open: Mutex<Vec<OpenDesktop>>,
}

#[derive(Clone)]
struct OpenDesktop {
    input: SessionInput,
    ended: CancellationToken,
}

/// How ending the open sessions went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ended {
    pub(crate) sessions: usize,
    /// Every one of them ended within the limit.
    pub(crate) is_complete: bool,
}

impl OpenDesktops {
    /// Keeps `input` until the returned guard is dropped, which says the session ended.
    pub(crate) fn add(&self, input: SessionInput) -> DropGuard {
        let ended = CancellationToken::new();
        let mut open = self.open.lock();
        open.retain(|session| !session.ended.is_cancelled());
        open.push(OpenDesktop {
            input,
            ended: ended.clone(),
        });
        ended.drop_guard()
    }

    pub(crate) fn has_open(&self) -> bool {
        self.open
            .lock()
            .iter()
            .any(|session| !session.ended.is_cancelled())
    }

    /// Ends the input of every open session and waits, at most `limit`, until all of them
    /// ended. `None` when none was open.
    pub(crate) async fn end_all(&self, limit: Duration) -> Option<Ended> {
        let open: Vec<OpenDesktop> = {
            let mut open = self.open.lock();
            open.retain(|session| !session.ended.is_cancelled());
            open.clone()
        };
        if open.is_empty() {
            return None;
        }
        let ending = async {
            for session in &open {
                // A channel that is already gone ends the session by itself.
                let _ = session.input.eof().await;
            }
            for session in &open {
                session.ended.cancelled().await;
            }
        };
        let is_complete = tokio::time::timeout(limit, ending).await.is_ok();
        Some(Ended {
            sessions: open.len(),
            is_complete,
        })
    }
}
