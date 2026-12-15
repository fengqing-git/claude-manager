//! One-time tickets for the loads the app makes. Tauri counts a custom scheme's pages as the
//! app's own, so a plugin page shown as a window's page would get the window's commands. The
//! navigation guards cannot tell a frame from a window on macOS, so a plugin page may load only
//! with a ticket the app made for a frame it is opening, and each ticket loads once: the page
//! can't reload itself, go to another page, or be dragged or opened in the window's place.

use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::address::PluginAddress;

/// Long enough for a frame to start loading after the app asked for it.
const LIFETIME: Duration = Duration::from_secs(30);
/// Far more frames than a window opens at once; the oldest go first.
const MAX_WAITING: usize = 64;
/// 128 random bits, in lowercase hex.
const TOKEN_LENGTH: usize = 32;

#[derive(Default)]
pub(crate) struct FrameTickets {
    waiting: Mutex<Vec<Ticket>>,
}

struct Ticket {
    token: String,
    /// The window whose frame is to load it.
    window: String,
    address: PluginAddress,
    issued: Instant,
}

impl FrameTickets {
    /// A ticket for one load of `address` in a frame of `window`.
    pub(crate) fn issue(&self, window: &str, address: PluginAddress) -> String {
        self.issue_at(window, address, Instant::now())
    }

    /// Whether a ticket for exactly `address` in `window` waits under `token`; it is used up
    /// either way.
    pub(crate) fn redeem(&self, window: &str, address: &PluginAddress, token: &str) -> bool {
        self.redeem_at(window, address, token, Instant::now())
    }

    fn issue_at(&self, window: &str, address: PluginAddress, now: Instant) -> String {
        let token = uuid::Uuid::new_v4().simple().to_string();
        let mut waiting = self.lock();
        waiting.retain(|ticket| now.duration_since(ticket.issued) < LIFETIME);
        if waiting.len() >= MAX_WAITING {
            waiting.remove(0);
        }
        waiting.push(Ticket {
            token: token.clone(),
            window: window.to_owned(),
            address,
            issued: now,
        });
        token
    }

    fn redeem_at(&self, window: &str, address: &PluginAddress, token: &str, now: Instant) -> bool {
        let mut waiting = self.lock();
        let Some(index) = waiting.iter().position(|ticket| ticket.token == token) else {
            return false;
        };
        let ticket = waiting.remove(index);
        ticket.window == window
            && ticket.address == *address
            && now.duration_since(ticket.issued) < LIFETIME
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Ticket>> {
        // Tickets are added and removed whole; a panic elsewhere leaves the list sound.
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Whether `text` looks like a token this module makes.
pub(crate) fn is_token(text: &str) -> bool {
    text.len() == TOKEN_LENGTH
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(slug: &str) -> PluginAddress {
        PluginAddress::new(slug, "ui/index.html").unwrap()
    }

    #[test]
    fn a_ticket_loads_its_page_once() {
        let tickets = FrameTickets::default();
        let token = tickets.issue("main", page("weather"));
        assert!(is_token(&token), "{token}");
        assert!(tickets.redeem("main", &page("weather"), &token));
        assert!(
            !tickets.redeem("main", &page("weather"), &token),
            "used twice"
        );
    }

    #[test]
    fn a_ticket_names_one_file_of_one_plugin() {
        let tickets = FrameTickets::default();
        let token = tickets.issue("main", page("weather"));
        assert!(!tickets.redeem("main", &page("notes"), &token));
        // A wrong try uses it up: a page can't probe for the ticket of another.
        assert!(!tickets.redeem("main", &page("weather"), &token));
        let token = tickets.issue("main", page("weather"));
        let other_file = PluginAddress::new("weather", "ui/other.html").unwrap();
        assert!(!tickets.redeem("main", &other_file, &token));
    }

    #[test]
    fn a_ticket_loads_in_the_window_it_was_made_for() {
        let tickets = FrameTickets::default();
        let token = tickets.issue("main", page("weather"));
        assert!(!tickets.redeem("plugin-weather:forecast", &page("weather"), &token));
        assert!(!tickets.redeem("main", &page("weather"), &token), "used up");
    }

    #[test]
    fn unknown_and_expired_tickets_load_nothing() {
        let tickets = FrameTickets::default();
        let start = Instant::now();
        assert!(!tickets.redeem("main", &page("weather"), "0123456789abcdef0123456789abcdef"));
        let token = tickets.issue_at("main", page("weather"), start);
        assert!(!tickets.redeem_at("main", &page("weather"), &token, start + LIFETIME));
    }

    #[test]
    fn keeps_a_bounded_number_waiting() {
        let tickets = FrameTickets::default();
        let first = tickets.issue("main", page("weather"));
        let rest: Vec<String> = (0..MAX_WAITING)
            .map(|_| tickets.issue("main", page("weather")))
            .collect();
        assert_eq!(tickets.lock().len(), MAX_WAITING);
        assert!(
            !tickets.redeem("main", &page("weather"), &first),
            "the oldest went first"
        );
        assert!(tickets.redeem("main", &page("weather"), rest.last().unwrap()));
    }

    #[test]
    fn tokens_differ_every_time() {
        let tickets = FrameTickets::default();
        let a = tickets.issue("main", page("weather"));
        let b = tickets.issue("main", page("weather"));
        assert_ne!(a, b);
        assert!(!is_token("0123456789ABCDEF0123456789ABCDEF"));
        assert!(!is_token("0123"));
    }
}
