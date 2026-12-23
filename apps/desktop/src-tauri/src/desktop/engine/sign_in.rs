//! The `claude://` links Linux's Claude Desktop takes as a second launch would: the return of a
//! sign-in that finished in the account's browser, and a conversation the person goes on with
//! there (`claude://resume`), both of which the daemon hands over. A program in Linux may hand
//! Claude Desktop such a link too, which never brings it forward. Only `claude://` links, only
//! while Claude Desktop runs, a few a minute each (Linux's never use up the person's, nor
//! conversations a sign-in's); never logged. A conversation asked for while Claude Desktop still
//! opens waits a while for its first window, the newest alone.

use std::time::Duration;

use cm_desktop_wire::{ToGuest, is_claude_link};
use tokio::time::Instant;

use super::{Effect, Engine};
use crate::desktop::bucket::Bucket;

/// Links in a row, then one more after each interval: a few a minute.
const BURST: u32 = 3;
const REFILL: Duration = Duration::from_secs(20);
/// Conversations go at the person's pace, who may ask for one again at once.
const CONVERSATION_BURST: u32 = 10;
const CONVERSATION_REFILL: Duration = Duration::from_secs(3);
/// The daemon waits 40 seconds for Claude Desktop to take a conversation up, then lets the person
/// go on with it here: one that waited longer than this for a window is no longer handed over.
const CONVERSATION_WAIT: Duration = Duration::from_secs(30);

pub(super) fn links() -> Bucket {
    Bucket::new(BURST, REFILL)
}

pub(super) fn conversation_links() -> Bucket {
    Bucket::new(CONVERSATION_BURST, CONVERSATION_REFILL)
}

/// Whether `url` opens a conversation, as the daemon writes it (`conversations.continueInDesktop`).
fn opens_conversation(url: &str) -> bool {
    url.starts_with("claude://resume?") && is_claude_link(url)
}

impl Engine {
    /// Hands Linux the person's link and brings the session forward; false when it was
    /// dropped.
    pub(in crate::desktop) fn open_uri(&mut self, url: String, now: Instant) -> bool {
        let is_conversation = opens_conversation(&url);
        if is_conversation && !self.has_run {
            tracing::info!(
                bytes = url.len(),
                "keeping a conversation for Claude Desktop's first window"
            );
            self.intent.opened(now);
            self.waiting_conversation = Some((url, now));
            return true;
        }
        if !self.takes_claude_link(&url, false, now) {
            return false;
        }
        tracing::info!(
            bytes = url.len(),
            is_conversation,
            "handing Claude Desktop the person's link"
        );
        // They just finished signing in, or asked for it here: the session may come forward.
        self.intent.opened(now);
        self.handed_over(&url, false, now);
        self.guest(ToGuest::OpenUri { url });
        self.effects.push(Effect::Raise);
        true
    }

    /// The conversation asked for before Claude Desktop had a window, now that its first one
    /// opens: in front already, as the person opened it.
    pub(super) fn send_waiting_conversation(&mut self, now: Instant) {
        let Some((url, asked)) = self.waiting_conversation.take() else {
            return;
        };
        if now.saturating_duration_since(asked) > CONVERSATION_WAIT {
            tracing::info!(
                bytes = url.len(),
                "dropped a conversation Claude Desktop's first window came too late for"
            );
            return;
        }
        tracing::info!(
            bytes = url.len(),
            "handing Claude Desktop the conversation it was opened for"
        );
        self.guest(ToGuest::OpenUri { url });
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
        } else if opens_conversation(url) {
            &mut self.conversation_links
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
