//! Google Chrome inside the accounts' Linux, their only browser (`docs/browser.md`). While it
//! is ([`GuestBrowser::is_active`]: on macOS, unless the daemon was started with
//! `legacy_host_browser`), this computer's account browser is never started, and whatever would
//! open a page in an account's browser ends in [`GuestBrowser::show`].
//!
//! - A page goes to the account's Google Chrome stream (`desktop.open`). While none runs it
//!   waits (a few, for a few minutes), the app is asked to open one (`desktop.wanted`, also in
//!   the snapshot), and the app is brought up if no window of it listens.
//! - What a program inside Linux asks to open (a terminal's link, or the account's hub) comes
//!   through [`GuestBrowser::from_guest`]: web pages are shown, a `claude://` link goes back to
//!   the account's Claude Desktop, anything else is ignored. It is untrusted and rate limited,
//!   and no address is logged with its query.
//!
//! Linux itself writes the wiring that makes everything there use Google Chrome, and installs it
//! (`cm_instance::InstanceSpec::guest_browser`): at every start, so accounts from before need
//! nothing from the user. The old account browser's data is not moved.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::{InstanceId, SessionId};
use cm_proto::{DesktopApp, DesktopWanted, Event};
use tokio::time::Instant;
use url::Url;

use crate::events::EventBus;
use crate::login::Logins;
use crate::streams::desktop::{DesktopSessions, Link, Shown};

/// What Linux may ask for in one account within [`WINDOW`], web pages, `claude://` links and
/// sign-ins counted apart.
const FROM_LINUX: usize = 5;
const WINDOW: Duration = Duration::from_secs(10);

pub(crate) struct GuestBrowser {
    is_active: bool,
    desktop: DesktopSessions,
    events: EventBus,
    logins: Arc<Logins>,
    /// When Linux asked lately, by account and what for.
    asked: Mutex<HashMap<(InstanceId, Kind), VecDeque<Instant>>>,
}

/// What Linux asked for, each with its own limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Page,
    Claude,
    SignIn,
}

/// What a program in Linux asked to open.
enum Asked {
    Page(Url),
    Claude(String),
}

impl Asked {
    /// `None` for anything but a web page or a `claude://` link.
    fn read(link: &str) -> Option<Self> {
        if cm_desktop_wire::is_claude_link(link) {
            return Some(Self::Claude(link.to_owned()));
        }
        crate::browser::validate_url(link).ok().map(Self::Page)
    }
}

impl GuestBrowser {
    pub(crate) fn new(events: EventBus, logins: Arc<Logins>, is_active: bool) -> Arc<Self> {
        Arc::new(Self {
            is_active,
            desktop: DesktopSessions::default(),
            events,
            logins,
            asked: Mutex::default(),
        })
    }

    /// Whether the accounts' browser is Google Chrome in their Linux. Where it is not, this
    /// computer's account browser is used and nothing here does anything.
    pub(crate) fn is_active(&self) -> bool {
        self.is_active
    }

    /// The desktop streams, which this shares with `desktop.open`.
    pub(crate) fn desktop(&self) -> &DesktopSessions {
        &self.desktop
    }

    /// Shows `url`, or only the browser itself, in the Google Chrome of the account
    /// `instance`, as the person asked: it may take the focus. The caller has checked
    /// [`Self::is_active`], the account and the address.
    pub(crate) fn show(&self, instance: InstanceId, url: Option<&Url>) {
        self.deliver(instance, url, false);
    }

    /// The same for a page a program in Linux asked for, which must not take the focus.
    pub(crate) fn show_from_guest(&self, instance: InstanceId, url: &Url) {
        self.deliver(instance, Some(url), true);
    }

    fn deliver(&self, instance: InstanceId, url: Option<&Url>, from_guest: bool) {
        let link = url.map(|url| Link {
            url: url.as_str().to_owned(),
            from_guest,
        });
        let shown = self.desktop.show_page(instance, link);
        tracing::debug!(%instance, ?shown, has_page = url.is_some(), "a page for Google Chrome");
        // A page reaches a running Google Chrome by itself; without one, asking for the
        // browser raises the window it has.
        let asks = match shown {
            Shown::Wanted => true,
            Shown::Running => url.is_none(),
            Shown::Opening => false,
        };
        if asks {
            self.events.publish(Event::DesktopWanted(DesktopWanted {
                instance,
                app: DesktopApp::Chrome,
            }));
            self.logins.bring_up_app_unless_watched();
        }
    }

    /// A program in `instance`'s Linux asked to open `link`. Nothing happens while the
    /// accounts' browser is this computer's.
    #[allow(
        clippy::wrong_self_convention,
        reason = "a link from the guest, not a conversion"
    )]
    pub(crate) fn from_guest(&self, instance: InstanceId, link: &str) {
        if !self.is_active {
            return;
        }
        let Some(asked) = Asked::read(link) else {
            tracing::debug!(%instance, "ignored a link from Linux that is neither a web page nor Claude's");
            return;
        };
        let kind = match asked {
            Asked::Page(_) => Kind::Page,
            Asked::Claude(_) => Kind::Claude,
        };
        if !self.admits(instance, kind) {
            tracing::debug!(%instance, "ignored a link from Linux: too many at once");
            return;
        }
        match asked {
            Asked::Page(url) => {
                tracing::debug!(%instance, host = url.host_str().unwrap_or(""), "Linux asked to open a page");
                self.show_from_guest(instance, &url);
            }
            Asked::Claude(link) => {
                if !self.desktop.hand_link(instance, link) {
                    tracing::debug!(%instance, "no Claude Desktop took a link from Linux");
                }
            }
        }
    }

    /// A program in a terminal session of `instance` asked to open `url`. Whether it became a
    /// pending sign-in. While Linux has the browser and Google Chrome is there (`has_chrome`),
    /// the sign-in keeps Claude Code's own redirect, which Chrome reaches; without it (not
    /// installed yet, or it could not be), the link is the one that works in any browser, with
    /// a code to paste. Other pages are shown in Linux.
    pub(crate) fn terminal_link(
        &self,
        instance: InstanceId,
        session: SessionId,
        url: &Url,
        has_chrome: bool,
    ) -> bool {
        if !self.is_active {
            return self.logins.opened(instance, session, url);
        }
        // A session that signs Claude Code in for the app may ask for its own page alone.
        if !self.logins.is_expected(session) {
            if !crate::login::is_authorization(url, None) {
                self.from_guest(instance, url.as_str());
                return false;
            }
            if !self.admits(instance, Kind::SignIn) {
                tracing::debug!(%instance, "ignored a sign-in from Linux: too many at once");
                return false;
            }
        }
        if has_chrome {
            self.logins.opened_in_linux(instance, session, url)
        } else {
            self.logins.opened(instance, session, url)
        }
    }

    fn admits(&self, instance: InstanceId, kind: Kind) -> bool {
        let now = Instant::now();
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = asked.entry((instance, kind)).or_default();
        while recent
            .front()
            .is_some_and(|at| now.saturating_duration_since(*at) >= WINDOW)
        {
            recent.pop_front();
        }
        if recent.len() >= FROM_LINUX {
            return false;
        }
        recent.push_back(now);
        true
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
