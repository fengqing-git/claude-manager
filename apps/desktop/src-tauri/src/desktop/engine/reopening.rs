//! What the app is still wanted for when its session ends. An app without a window ends in
//! Linux, and the person may ask for it again just then: what they asked for reaches Linux too
//! late, so the next session does it (`session::ending`).

use std::time::Duration;

use tokio::time::Instant;

use super::Engine;

/// How long a window may take to go once the person closed it. What they asked for no longer
/// before it went may have come to nothing with it.
const CLOSING_LIMIT: Duration = Duration::from_secs(2);
/// Links kept, as many as wait for an app that starts.
const MAX_LINKS: usize = 16;

/// A link for the app, and whether only a program in Linux asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::desktop) struct Link {
    pub(in crate::desktop) url: String,
    pub(in crate::desktop) from_guest: bool,
}

/// What a session opens for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::desktop) struct Wanted {
    /// The person asked for the app itself.
    pub(in crate::desktop) is_asked: bool,
    pub(in crate::desktop) links: Vec<Link>,
}

impl Wanted {
    /// The person opened the app.
    pub(in crate::desktop) fn asked() -> Self {
        Self {
            is_asked: true,
            links: Vec::new(),
        }
    }

    pub(in crate::desktop) fn is_nothing(&self) -> bool {
        !self.is_asked && self.links.is_empty()
    }

    /// Whether the person asked for any of it, not only programs in Linux.
    pub(in crate::desktop) fn is_persons(&self) -> bool {
        self.is_asked || self.links.iter().any(|link| !link.from_guest)
    }

    pub(in crate::desktop) fn add(&mut self, url: String, from_guest: bool) {
        if self.links.len() < MAX_LINKS {
            self.links.push(Link { url, from_guest });
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Reopening {
    /// The person asked for the app while its last window was closing.
    asked: Option<Instant>,
    /// Links Linux was handed while its last window was closing or gone, and when.
    links: Vec<(Instant, Link)>,
}

impl Reopening {
    /// A window is there, and what was asked for with it.
    pub(super) fn shown(&mut self) {
        *self = Self::default();
    }

    /// The last window went; true when the person asked for the app as it was closing.
    fn last_window_went(&mut self, now: Instant) -> bool {
        let is_late = |at: Instant| now.saturating_duration_since(at) < CLOSING_LIMIT;
        self.links.retain(|(at, _)| is_late(*at));
        self.asked.take().is_some_and(is_late)
    }
}

impl Engine {
    /// The person asked for the app while it has windows: the last may be closing just now.
    pub(in crate::desktop) fn asked_with_windows(&mut self, now: Instant) {
        if self.is_closing(now) {
            self.reopening.asked = Some(now);
        }
    }

    /// `url` goes to Linux: a link that shows no window before the app is over there is for the
    /// next session.
    pub(super) fn handed_over(&mut self, url: &str, from_guest: bool, now: Instant) {
        let is_gone = self.has_run && self.toplevels.is_empty();
        if (is_gone || self.is_closing(now)) && self.reopening.links.len() < MAX_LINKS {
            let link = Link {
                url: url.to_owned(),
                from_guest,
            };
            self.reopening.links.push((now, link));
        }
    }

    pub(super) fn last_window_went(&mut self, now: Instant) {
        if self.reopening.last_window_went(now) {
            self.is_awaited = true;
            self.activate();
        }
    }

    /// What the app was asked for since its last window went, and has shown no window for.
    /// Nothing for one that never had a window: one that cannot start is not tried for ever.
    pub(in crate::desktop) fn take_wanted(&mut self) -> Wanted {
        if !self.has_run || !self.toplevels.is_empty() {
            return Wanted::default();
        }
        let links = std::mem::take(&mut self.reopening.links);
        Wanted {
            is_asked: std::mem::take(&mut self.is_awaited),
            links: links.into_iter().map(|(_, link)| link).collect(),
        }
    }

    /// Whether the person just closed every window there is.
    fn is_closing(&self, now: Instant) -> bool {
        !self.toplevels.is_empty()
            && self.toplevels.values().all(|state| {
                state
                    .close_requested_at
                    .is_some_and(|at| now.saturating_duration_since(at) < CLOSING_LIMIT)
            })
    }
}
