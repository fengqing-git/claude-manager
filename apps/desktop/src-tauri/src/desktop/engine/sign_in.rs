//! The return of a sign-in that finished in the account's browser: the daemon hands over the
//! `claude://` link the page asked for, and Linux's Claude Desktop takes it as a second launch
//! would. A program in Linux may hand Claude Desktop such a link too, which never brings it
//! forward. Only `claude://` links, only while Claude Desktop runs, a few a minute each (Linux's
//! never use up the person's); never logged.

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
    /// Hands Linux the person's link and brings the session forward; false when it was
    /// dropped.
    pub(in crate::desktop) fn open_uri(&mut self, url: String, now: Instant) -> bool {
        if !self.takes_claude_link(&url, false, now) {
            return false;
        }
        tracing::info!(bytes = url.len(), "handing Claude Desktop a sign-in return");
        // The person just finished signing in: the session may come forward.
        self.intent.opened(now);
        self.guest(ToGuest::OpenUri { url });
        self.effects.push(Effect::Raise);
        true
    }

    /// Hands Linux a link a program there asked for, leaving the session where it is and the
    /// focus where it is; false when it was dropped.
    pub(super) fn guest_uri(&mut self, url: String, now: Instant) -> bool {
        if !self.takes_claude_link(&url, true, now) {
            return false;
        }
        tracing::info!(
            bytes = url.len(),
            "handing Claude Desktop a link from Linux"
        );
        self.guest(ToGuest::OpenUri { url });
        true
    }

    fn takes_claude_link(&mut self, url: &str, from_guest: bool, now: Instant) -> bool {
        if !is_claude_link(url) {
            tracing::info!(
                bytes = url.len(),
                from_guest,
                "dropped a link for Claude Desktop that is not a claude:// link"
            );
            return false;
        }
        if !self.has_hello || !self.has_run {
            tracing::info!(from_guest, "dropped a link before Claude Desktop runs");
            return false;
        }
        let bucket = if from_guest {
            &mut self.guest_claude_links
        } else {
            &mut self.sign_in_links
        };
        if !bucket.take(now) {
            tracing::info!(
                from_guest,
                "dropped a link for Claude Desktop over the limit"
            );
            return false;
        }
        true
    }
}
