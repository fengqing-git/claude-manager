//! The links the daemon hands a session, by its app. Claude Desktop gets `claude://` links
//! (`sign_in`). Google Chrome gets web pages: whatever in the account asks for its browser, and
//! Claude Code's own sign-in first of all; and files of a shared folder, whose `file://` links
//! only the daemon makes. Those open as new tabs and arrive before there is any
//! window, so they go to Linux as soon as it was greeted, and Linux starts Chrome with the ones
//! that come before it runs. The daemon limits them already; only a few a second pass here too.
//! Never logged.
//!
//! What the person asked for may bring the session forward; what only a program in Linux asked
//! for never does, nor does it take back what the person asked for: Chrome the person opened
//! still comes forward when Linux's page reached it first. Which of the two a link is, the
//! daemon says: a linked window's is believed only while the person is in that program
//! (`Intent::trusts_link`).

use std::time::Duration;

use cm_desktop_wire::{ToGuest, is_page_link};
use cm_model::DesktopApp;
use tokio::time::Instant;

use super::{Effect, Engine, Native};
use crate::desktop::bucket::Bucket;

/// Pages in a row (the daemon keeps eight for a session that opens), then a few a second.
const BURST: u32 = 16;
const REFILL: Duration = Duration::from_millis(500);
/// Pages kept until Linux was greeted.
const MAX_WAITING: usize = 16;

pub(super) fn links() -> Bucket {
    Bucket::new(BURST, REFILL)
}

impl Engine {
    /// A link the daemon says the person asked for; false when it was dropped. `is_in_front`:
    /// one of this program's windows has the focus, whichever session's it is, so a link clicked
    /// in Claude Desktop brings up Google Chrome.
    pub(in crate::desktop) fn link(
        &mut self,
        url: String,
        is_in_front: bool,
        now: Instant,
    ) -> bool {
        if !self.intent.trusts_link(is_in_front) {
            return self.guest_link(url, now);
        }
        match self.app {
            DesktopApp::Claude => self.open_uri(url, now),
            DesktopApp::Chrome => self.open_page(url, false, now),
        }
    }

    /// A link a program in Linux asked for: a web page for Google Chrome, a `claude://` link
    /// for Claude Desktop. The app takes it, but the session neither comes forward nor takes
    /// the focus for it.
    pub(in crate::desktop) fn guest_link(&mut self, url: String, now: Instant) -> bool {
        match self.app {
            DesktopApp::Claude => self.guest_uri(url, now),
            DesktopApp::Chrome => self.open_page(url, true, now),
        }
    }

    fn open_page(&mut self, url: String, from_guest: bool, now: Instant) -> bool {
        if !is_page_link(&url) {
            tracing::info!(
                bytes = url.len(),
                "dropped a page that is not an http(s) or file link"
            );
            return false;
        }
        if !self.page_links.take(now) {
            tracing::info!("dropped a page over the limit");
            return false;
        }
        if !from_guest {
            // The person asks for the browser: the session may come forward.
            self.opened(now);
        }
        // Greeted: `hello` has gone to Linux, which is what it reads first.
        if self.output.is_some() {
            self.handed_over(&url, from_guest, now);
            self.guest(ToGuest::OpenPage { url });
            if !from_guest {
                self.effects.push(Effect::Raise);
            } else if self.focused.is_none()
                && let Some(id) = self.toplevels.keys().next().copied()
            {
                self.native(id, Native::Attention);
            }
        } else if self.waiting_pages.len() < MAX_WAITING {
            self.waiting_pages.push(url);
        } else {
            tracing::info!("dropped a page behind too many others");
            return false;
        }
        true
    }

    /// The pages that came before Linux was greeted, right after the greeting.
    pub(super) fn send_waiting_pages(&mut self) {
        for url in std::mem::take(&mut self.waiting_pages) {
            self.guest(ToGuest::OpenPage { url });
        }
    }
}
