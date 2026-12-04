//! Google Chrome inside the accounts' Linux: the team browser, which the server turns on for
//! some people (`docs/browser.md`). While it is the accounts' browser
//! ([`GuestBrowser::is_active`]: the signed-in person has the team browser, on a computer that
//! shows Linux's apps as its own), this computer's account browser is never started, and
//! whatever would open a page in an account's browser ends in [`GuestBrowser::show`]. The
//! switch may turn while accounts run ([`follow`]): their Linux is rewired at once, Chrome is
//! installed in the background, and this computer's account browsers close.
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::{InstanceId, SessionId};
use cm_proto::{DesktopApp, DesktopWanted, Event, GuestBrowserState};
use tokio::time::Instant;
use url::Url;

use crate::events::EventBus;
use crate::login::Logins;
use crate::options::GuestBrowserChoice;
use crate::streams::desktop::{DesktopSessions, Link, Shown};

/// Where Linux's apps are shown as apps of this computer: a Dock app of its own on macOS, a
/// taskbar group of its own on Windows.
const IS_SUPPORTED: bool = cfg!(any(target_os = "macos", windows));

/// What Linux may ask for in one account within [`WINDOW`], web pages, `claude://` links and
/// sign-ins counted apart.
const FROM_LINUX: usize = 5;
const WINDOW: Duration = Duration::from_secs(10);

pub(crate) struct GuestBrowser {
    choice: GuestBrowserChoice,
    is_active: AtomicBool,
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
    /// `team_browser`: whether the signed-in person has it, as the daemon starts.
    pub(crate) fn new(
        events: EventBus,
        logins: Arc<Logins>,
        choice: GuestBrowserChoice,
        team_browser: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            choice,
            is_active: AtomicBool::new(wanted(choice, team_browser)),
            desktop: DesktopSessions::default(),
            events,
            logins,
            asked: Mutex::default(),
        })
    }

    /// Whether the accounts' browser is Google Chrome in their Linux. Where it is not, this
    /// computer's account browser is used and nothing here does anything.
    pub(crate) fn is_active(&self) -> bool {
        self.is_active.load(Ordering::Acquire)
    }

    /// Takes the signed-in person's switch as it now is; `Some` with the new state when the
    /// accounts' browser changes, which clients hear (`browser.guest`).
    fn follow_switch(&self, team_browser: bool) -> Option<bool> {
        let is_active = wanted(self.choice, team_browser);
        if self.is_active.swap(is_active, Ordering::AcqRel) == is_active {
            return None;
        }
        self.events
            .publish(Event::GuestBrowser(GuestBrowserState { is_active }));
        Some(is_active)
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

    /// A program in `instance`'s Linux asked to open `link`. Nothing happens while the
    /// accounts' browser is this computer's.
    #[allow(
        clippy::wrong_self_convention,
        reason = "a link from the guest, not a conversion"
    )]
    pub(crate) fn from_guest(&self, instance: InstanceId, link: &str) {
        if !self.is_active() {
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
                if !self.desktop.hand_link_from_guest(instance, link) {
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
        if !self.is_active() {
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

/// Whether Google Chrome in Linux is the accounts' browser, by the daemon's choice and the
/// signed-in person's switch.
fn wanted(choice: GuestBrowserChoice, team_browser: bool) -> bool {
    IS_SUPPORTED
        && match choice {
            GuestBrowserChoice::Server => team_browser,
            GuestBrowserChoice::Always => true,
            GuestBrowserChoice::Never => false,
        }
}

/// Follows the signed-in person's team browser switch until the daemon stops: someone else
/// signs in, or staff turn it in the console.
pub(crate) fn follow(daemon: &Arc<crate::daemon::Daemon>) {
    let mut switch = daemon.auth.team_browser();
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move {
        loop {
            let team_browser = *switch.borrow_and_update();
            if let Some(is_active) = daemon.guest_browser.follow_switch(team_browser) {
                apply(&daemon, is_active).await;
            }
            tokio::select! {
                () = daemon.shutdown.cancelled() => return,
                changed = switch.changed() => if changed.is_err() {
                    return;
                },
            }
        }
    });
}

/// The accounts' browser changed: every account's Linux is rewired (at once where it runs,
/// at its next start otherwise), and on turning to Google Chrome this computer's account
/// browsers close. Pages already shown in either browser stay where they are.
async fn apply(daemon: &Arc<crate::daemon::Daemon>, is_active: bool) {
    tracing::info!(
        is_active,
        "the accounts' browser changed with the team browser switch"
    );
    if !is_active {
        // Pages and sign-ins that waited for Chrome would only fail now: those sign-ins keep
        // Claude Code's redirect to its listener in Linux, which this computer cannot reach.
        daemon.desktop.forget_all_pages();
        daemon.logins.end_in_linux();
    }
    for (id, handle) in daemon.instances.all_with_ids() {
        if let Some(account) = handle.account().cloned() {
            let daemon = Arc::clone(daemon);
            // One change at a time per account, each with the switch as it is by then, so
            // quick flips end with Linux wired as the last one says.
            tokio::spawn(async move {
                let lock = daemon.instance_update_lock(id);
                let _turn = lock.lock().await;
                account
                    .set_guest_browser(daemon.guest_browser.is_active())
                    .await;
            });
        }
        if is_active
            && let Err(error) = daemon
                .browsers
                .close(id, crate::browser::CloseCause::GuestBrowser)
                .await
        {
            tracing::warn!(instance = %id, code = %error.code, "could not close the account browser");
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
