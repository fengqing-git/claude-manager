//! Whether the accounts' browser is Google Chrome in Linux (`GuestBrowserState`), as the daemon
//! last said: only Claude Manager follows it, and opens pages in an account's Chrome here first
//! (`pages`). Unknown while the daemon is out of reach.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use cm_proto::Event;
use tauri::{AppHandle, Manager};

use crate::link::{DaemonLink, LinkEvent};

const UNKNOWN: u8 = 0;
const INACTIVE: u8 = 1;
const ACTIVE: u8 = 2;

#[derive(Clone, Default)]
pub(crate) struct GuestBrowser(Arc<AtomicU8>);

impl GuestBrowser {
    pub(crate) fn is_active(&self) -> Option<bool> {
        match self.0.load(Ordering::Relaxed) {
            ACTIVE => Some(true),
            INACTIVE => Some(false),
            _ => None,
        }
    }

    fn hear(&self, event: LinkEvent<'_>) {
        let state = match event {
            LinkEvent::Daemon(event) => match is_active_in(event) {
                Some(true) => ACTIVE,
                Some(false) => INACTIVE,
                None => return,
            },
            LinkEvent::Disconnected => UNKNOWN,
            LinkEvent::Connected(_) => return,
        };
        self.0.store(state, Ordering::Relaxed);
    }
}

/// Add before the link starts, so the first snapshot is heard.
pub(crate) fn follow(app: &AppHandle, link: &DaemonLink) {
    let guest = GuestBrowser::default();
    app.manage(guest.clone());
    link.add_listener(move |event| guest.hear(event));
}

fn is_active_in(event: &Event) -> Option<bool> {
    match event {
        Event::Snapshot(snapshot) => Some(snapshot.guest_browser),
        Event::GuestBrowser(state) => Some(state.is_active),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::GuestBrowserState;

    use super::*;

    #[test]
    fn follows_what_the_daemon_says_and_forgets_it_when_out_of_reach() {
        let guest = GuestBrowser::default();
        assert_eq!(guest.is_active(), None);
        let active = Event::GuestBrowser(GuestBrowserState { is_active: true });
        guest.hear(LinkEvent::Daemon(&active));
        assert_eq!(guest.is_active(), Some(true));
        let other = Event::GuestBrowser(GuestBrowserState { is_active: false });
        guest.hear(LinkEvent::Daemon(&other));
        assert_eq!(guest.is_active(), Some(false));
        guest.hear(LinkEvent::Disconnected);
        assert_eq!(guest.is_active(), None);
    }
}
