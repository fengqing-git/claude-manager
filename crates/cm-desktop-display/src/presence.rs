//! Whether the app is still there. Electron restarts itself (developer mode, "Save &
//! Restart"): the first main process exits and a new one connects again. The session ends
//! only when no Wayland client of the app has been connected for a grace period.

use std::collections::HashSet;
use std::hash::Hash;
use std::time::{Duration, Instant};

pub(crate) const RESTART_GRACE: Duration = Duration::from_secs(20);

#[derive(Debug)]
pub(crate) struct Presence<K> {
    clients: HashSet<K>,
    grace: Duration,
    deadline: Option<Instant>,
    has_main_exited: bool,
    exit_code: Option<i32>,
}

impl<K: Hash + Eq> Presence<K> {
    pub fn new(grace: Duration) -> Self {
        Self {
            clients: HashSet::new(),
            grace,
            deadline: None,
            has_main_exited: false,
            exit_code: None,
        }
    }

    /// A client of the app connected: the app is (back) here.
    pub fn connected(&mut self, client: K) {
        self.clients.insert(client);
        self.deadline = None;
        if self.has_main_exited {
            // A new instance: the first one's exit code no longer describes the app.
            self.has_main_exited = false;
            self.exit_code = None;
        }
    }

    /// Returns the deadline when this left the app without clients.
    pub fn disconnected(&mut self, client: &K, now: Instant) -> Option<Instant> {
        if !self.clients.remove(client) {
            return None;
        }
        self.start_grace(now)
    }

    /// The session is starting the app again after it quit: wait for it to connect, as at
    /// the first launch.
    pub fn starting_again(&mut self) {
        self.deadline = None;
        self.has_main_exited = false;
        self.exit_code = None;
    }

    /// The first main process exited; returns the deadline when nothing of the app is
    /// connected.
    pub fn main_exited(&mut self, code: Option<i32>, now: Instant) -> Option<Instant> {
        self.has_main_exited = true;
        self.exit_code = code;
        self.start_grace(now)
    }

    fn start_grace(&mut self, now: Instant) -> Option<Instant> {
        if !self.clients.is_empty() {
            return None;
        }
        Some(*self.deadline.get_or_insert(now + self.grace))
    }

    /// The app is gone: no client came back before the deadline.
    pub fn is_gone(&self, now: Instant) -> bool {
        self.clients.is_empty() && self.deadline.is_some_and(|deadline| now >= deadline)
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRACE: Duration = Duration::from_secs(20);

    #[test]
    fn a_quit_ends_after_the_grace_period() {
        let start = Instant::now();
        let mut presence = Presence::new(GRACE);
        presence.connected(1);
        assert_eq!(presence.main_exited(Some(0), start), None);
        assert_eq!(presence.disconnected(&1, start), Some(start + GRACE));
        assert!(!presence.is_gone(start + Duration::from_secs(19)));
        assert!(presence.is_gone(start + GRACE));
        assert_eq!(presence.exit_code(), Some(0));
    }

    #[test]
    fn a_restart_keeps_the_session() {
        let start = Instant::now();
        let mut presence = Presence::new(GRACE);
        presence.connected(1);
        presence.disconnected(&1, start);
        presence.main_exited(Some(0), start);
        presence.connected(2);
        assert!(!presence.is_gone(start + GRACE * 2));
        assert_eq!(presence.exit_code(), None);
        presence.disconnected(&2, start + GRACE * 3);
        assert!(presence.is_gone(start + GRACE * 4));
    }

    #[test]
    fn another_connection_keeps_the_app_present() {
        let start = Instant::now();
        let mut presence = Presence::new(GRACE);
        presence.connected(1);
        presence.connected(2);
        assert_eq!(presence.disconnected(&1, start), None);
        assert!(!presence.is_gone(start + GRACE));
    }

    #[test]
    fn an_app_that_never_connects_ends_after_the_grace_period() {
        let start = Instant::now();
        let mut presence: Presence<u32> = Presence::new(GRACE);
        assert_eq!(presence.main_exited(Some(1), start), Some(start + GRACE));
        assert!(presence.is_gone(start + GRACE));
        assert_eq!(presence.exit_code(), Some(1));
    }

    #[test]
    fn starting_again_cancels_the_end() {
        let start = Instant::now();
        let mut presence = Presence::new(GRACE);
        presence.connected(1);
        presence.disconnected(&1, start);
        presence.main_exited(Some(0), start);
        presence.starting_again();
        assert!(!presence.is_gone(start + GRACE * 2));
        assert_eq!(presence.exit_code(), None);
        // The new one exiting without ever connecting ends the session after all.
        assert_eq!(
            presence.main_exited(Some(1), start + GRACE),
            Some(start + GRACE * 2)
        );
        assert!(presence.is_gone(start + GRACE * 2));
    }

    #[test]
    fn an_unknown_client_leaving_changes_nothing() {
        let start = Instant::now();
        let mut presence = Presence::new(GRACE);
        presence.connected(1);
        assert_eq!(presence.disconnected(&7, start), None);
        assert!(!presence.is_gone(start + GRACE));
    }
}
