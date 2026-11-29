//! The return of a sign-in that finished in the account's browser: the daemon hands over the
//! `claude://` link the page asked for, and Linux's Claude Desktop takes it as a second launch
//! would. Only `claude://` links, only while Claude Desktop runs, a few a minute; never logged.

use std::time::Duration;

use cm_desktop_wire::{ToGuest, is_claude_link};
use tokio::time::Instant;

use super::{Effect, Engine};
use crate::desktop::bucket::Bucket;

/// Links in a row, then one more after each interval: a few a minute.
const BURST: u32 = 3;
const REFILL: Duration = Duration::from_secs(20);

pub(super) fn links() -> Bucket {
    Bucket::new(BURST, REFILL)
}

impl Engine {
    /// Hands Linux the link and brings the session forward; false when it was dropped.
    pub(in crate::desktop) fn open_uri(&mut self, url: String, now: Instant) -> bool {
        if !is_claude_link(&url) {
            tracing::info!(
                bytes = url.len(),
                "dropped a sign-in return that is not a claude:// link"
            );
            return false;
        }
        if !self.has_hello || !self.has_run {
            tracing::info!("dropped a sign-in return before Claude Desktop runs");
            return false;
        }
        if !self.sign_in_links.take(now) {
            tracing::info!("dropped a sign-in return over the limit");
            return false;
        }
        tracing::info!(bytes = url.len(), "handing Claude Desktop a sign-in return");
        // The person just finished signing in: the session may come forward.
        self.intent.opened(now);
        self.guest(ToGuest::OpenUri { url });
        self.effects.push(Effect::Raise);
        true
    }
}
