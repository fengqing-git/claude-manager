//! Google Chrome inside the accounts' Linux, the accounts' browser (`docs/browser.md`): whatever
//! would open a page in an account's browser ends in [`GuestBrowser::show`].
//!
//! - A page goes to the account's Google Chrome stream (`desktop.open`). While none runs it
//!   waits (a few, for a few minutes), the app is asked to open one (`desktop.wanted`, also in
//!   the snapshot), and the app is brought up if no window of it listens.
//! - What a program inside Linux asks to open (a terminal's link, or the account's hub) comes
//!   through [`GuestBrowser::from_guest`]: web pages are shown, a `claude://` link goes back to
//!   the account's Claude Desktop, anything else is ignored. It is untrusted and rate limited,
//!   and no address is logged with its query. One that comes from the official sign-in page is
//!   told to `crate::engines::offers`, by the account alone.
//! - A sign-in of Claude Code asked for while Linux has no Google Chrome waits: `logins`
//!   installs it and shows the page then. No page is ever handed to another browser.
//!
//! Linux itself writes the wiring that makes everything there use Google Chrome, and installs it
//! (`cm_instance::InstanceSpec::guest_browser`): at every start, so accounts from before need
//! nothing from the user. The old account browser's data is not moved.

mod files;
mod logins;
mod url;

pub(crate) use files::open as open_file;
pub(crate) use logins::follow_logins;
pub(crate) use url::validate as validate_url;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ::url::Url;
use cm_model::{InstanceId, SessionId};
use cm_proto::{DesktopApp, DesktopWanted, Event};
use tokio::sync::broadcast;
use tokio::time::Instant;

use crate::events::EventBus;
use crate::login::Logins;
use crate::streams::desktop::{DesktopSessions, Link, Shown};

/// Where Linux's apps are shown as apps of this computer: a Dock app of its own on macOS, a
/// taskbar group of its own on Windows.
pub(crate) const IS_SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// What Linux may ask for in one account within [`WINDOW`], web pages, `claude://` links and
/// sign-ins counted apart.
const FROM_LINUX: usize = 5;
const WINDOW: Duration = Duration::from_secs(10);
/// Room for returns nobody has heard of yet.
const RETURNS: usize = 32;

pub(crate) struct GuestBrowser {
    desktop: DesktopSessions,
    events: EventBus,
    logins: Arc<Logins>,
    /// The accounts whose Claude Desktop the official sign-in page returned to.
    returns: broadcast::Sender<InstanceId>,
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
        validate_url(link).ok().map(Self::Page)
    }
}

impl GuestBrowser {
    pub(crate) fn new(events: EventBus, logins: Arc<Logins>) -> Arc<Self> {
        Arc::new(Self {
            desktop: DesktopSessions::default(),
            events,
            logins,
            returns: broadcast::Sender::new(RETURNS),
            asked: Mutex::default(),
        })
    }

    /// The desktop streams, which this shares with `desktop.open`.
    pub(crate) fn desktop(&self) -> &DesktopSessions {
        &self.desktop
    }

    /// The accounts whose Claude Desktop the official sign-in page returns to from now on:
    /// somebody came back from it, whoever that is, and an open Claude Desktop took the link.
    pub(crate) fn sign_in_returns(&self) -> broadcast::Receiver<InstanceId> {
        self.returns.subscribe()
    }

    /// Shows `url`, or only the browser itself, in the Google Chrome of the account
    /// `instance`, as the person asked: it may take the focus. The caller has checked the
    /// account and the address.
    pub(crate) fn show(&self, instance: InstanceId, url: Option<&Url>) {
        self.deliver(instance, url, false);
    }

    /// The same for a page a program in Linux asked for, which must not take the focus.
    pub(crate) fn show_from_guest(&self, instance: InstanceId, url: &Url) {
        self.deliver(instance, Some(url), true);
    }

    /// Shows the page of a sign-in the person has waited for since Google Chrome was missing.
    /// Chrome opens by itself for it, as they were told; the page takes no focus in one that
    /// runs already.
    pub(crate) fn show_awaited(&self, instance: InstanceId, url: &Url) {
        let page = Link {
            url: url.as_str().to_owned(),
            from_guest: true,
        };
        let shown = self.desktop.show_page(instance, Some(page));
        if matches!(shown, Shown::Wanted { .. }) {
            self.show(instance, None);
        }
    }

    fn deliver(&self, instance: InstanceId, url: Option<&Url>, from_guest: bool) {
        let link = url.map(|url| Link {
            url: url.as_str().to_owned(),
            from_guest,
        });
        let shown = self.desktop.show_page(instance, link);
        tracing::debug!(%instance, ?shown, has_page = url.is_some(), "a page for Google Chrome");
        // A page reaches a running Google Chrome by itself; without one, asking for the
        // browser raises the window it has. What only Linux asked for never brings the app or
        // Chrome up by itself: the app offers to open it.
        let is_persons = match shown {
            Shown::Wanted { is_persons } => Some(is_persons),
            Shown::Running => url.is_none().then_some(true),
            Shown::Opening => None,
        };
        if let Some(is_persons) = is_persons {
            self.events.publish(Event::DesktopWanted(DesktopWanted {
                instance,
                app: DesktopApp::Chrome,
                from_guest: !is_persons,
            }));
            if is_persons {
                self.logins.bring_up_app_unless_watched();
            }
        }
    }

    /// A program in `instance`'s Linux asked to open `link`.
    #[allow(
        clippy::wrong_self_convention,
        reason = "a link from the guest, not a conversion"
    )]
    pub(crate) fn from_guest(&self, instance: InstanceId, link: &str) {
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
                let is_return = url::is_sign_in_return(&link);
                if !self.desktop.hand_link_from_guest(instance, link) {
                    tracing::debug!(%instance, "no Claude Desktop took a link from Linux");
                } else if is_return {
                    tracing::debug!(%instance, "the sign-in page returned to Claude Desktop");
                    let _ = self.returns.send(instance);
                }
            }
        }
    }

    /// A program in a terminal session of `instance` asked to open `url`, which is the
    /// person's doing (`is_persons`) when they were typing there. Whether it became a pending
    /// sign-in: one that waits until Google Chrome is installed while Linux has none
    /// (`has_chrome`). Other pages are shown in Linux.
    pub(crate) fn terminal_link(
        &self,
        instance: InstanceId,
        session: SessionId,
        url: &Url,
        has_chrome: bool,
        is_persons: bool,
    ) -> bool {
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
            self.logins.opened(instance, session, url)
        } else {
            self.logins.held(instance, session, url, is_persons)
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
