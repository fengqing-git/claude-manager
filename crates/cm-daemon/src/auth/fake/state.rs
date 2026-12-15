//! Everything the fake server knows, behind one lock.

use std::collections::{HashMap, VecDeque};

use cm_proto::{Announcement, AuthPurpose};
use jiff::{SignedDuration, Timestamp};

use super::RecordedRequest;
use super::options::FakeSignInOptions;
use super::releases::{Release, Sabotage};
use crate::auth::signed::ManifestComponent;

pub(super) struct State {
    offset: SignedDuration,
    pub(super) access_ttl: SignedDuration,
    pub(super) unreachable: bool,
    pub(super) reject_turnstile: bool,
    pub(super) sign_in_options: FakeSignInOptions,
    pub(super) users: Vec<User>,
    /// By purpose and normalized email.
    pub(super) codes: HashMap<(Purpose, String), EmailCode>,
    pub(super) sessions: HashMap<String, Session>,
    /// By token digest.
    pub(super) access_tokens: HashMap<[u8; 32], AccessToken>,
    /// By token digest: the session each refresh token (current or rotated) belongs to.
    pub(super) refresh_tokens: HashMap<[u8; 32], String>,
    pub(super) avatars: HashMap<String, Avatar>,
    pub(super) components: HashMap<String, Vec<ManifestComponent>>,
    pub(super) announcements: Vec<Announcement>,
    /// Only to a signed-in caller, as those for the Team seats are.
    pub(super) seat_announcements: Vec<Announcement>,
    /// Injected failures by path, oldest first.
    pub(super) failures: HashMap<String, VecDeque<String>>,
    /// How long answers to a path wait after the request took effect.
    pub(super) answer_delays: HashMap<String, std::time::Duration>,
    pub(super) requests: Vec<RecordedRequest>,
    pub(super) releases: Vec<Release>,
    /// By platform.
    pub(super) minimum: HashMap<String, String>,
    pub(super) sabotage: Option<Sabotage>,
    pub(super) monitoring: super::monitoring::Monitoring,
    /// Receiver plugins, in upload order.
    pub(super) monitor_plugins: Vec<super::plugins::FakeMonitorPlugin>,
    /// Account copies admins uploaded, in upload order.
    pub(super) deliveries: Vec<super::deliveries::Delivery>,
    /// Bug reports, in the order they were started.
    pub(super) feedback: Vec<super::feedback::FakeFeedback>,
    /// After this many more chunks of bug reports arrive, the next one fails with `internal`.
    pub(super) feedback_chunk_failure: Option<u32>,
    /// Share pages and their uploads.
    pub(super) pages: super::pages::Pages,
    /// The store's developers: their names by user id.
    pub(super) developers: HashMap<String, String>,
    /// Each member's latest application to be a developer, as the store answers it, by user id.
    pub(super) applications: HashMap<String, serde_json::Value>,
    /// Whether the store is open (`GET /v1/store/status`): closed until a test opens it.
    pub(super) store_open: bool,
    /// Signing in in the browser.
    pub(super) web: super::web_sign_in::WebSignIns,
    pub(super) passkeys: super::passkeys::Passkeys,
}

pub(super) struct User {
    pub(super) id: String,
    pub(super) email: String,
    pub(super) username: String,
    pub(super) avatar_id: Option<String>,
    pub(super) banned: bool,
    /// The team browser staff turned on (`Me::team_browser`).
    pub(super) team_browser: bool,
    /// In registration order.
    pub(super) accounts: Vec<Account>,
}

pub(super) struct Account {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) created_at: Timestamp,
}

/// [`AuthPurpose`], as a map key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Purpose {
    Register,
    Login,
}

impl From<AuthPurpose> for Purpose {
    fn from(purpose: AuthPurpose) -> Self {
        match purpose {
            AuthPurpose::Register => Self::Register,
            AuthPurpose::Login => Self::Login,
        }
    }
}

pub(super) struct EmailCode {
    pub(super) code: String,
    pub(super) issued_at: Timestamp,
    pub(super) failures: u32,
}

pub(super) struct Session {
    pub(super) user_id: String,
    /// The device it signed in on (`X-CM-Device` must name it where checked).
    pub(super) device: String,
    pub(super) refresh: [u8; 32],
    /// Refresh tokens rotated away, by digest, with when: its own device may bring one back
    /// for a while, as when the answer to a renewal was lost.
    pub(super) retired: HashMap<[u8; 32], Timestamp>,
    pub(super) last_used: Timestamp,
    pub(super) revoked: bool,
    /// Said with `session_revoked` (`params.reason`), as the server says it.
    pub(super) revoke_reason: Option<&'static str>,
}

impl Session {
    pub(super) fn revoke(&mut self, reason: &'static str) {
        if !self.revoked {
            self.revoked = true;
            self.revoke_reason = Some(reason);
        }
    }
}

pub(super) struct AccessToken {
    pub(super) session_id: String,
    pub(super) expires_at: Timestamp,
}

pub(super) struct Avatar {
    pub(super) user_id: String,
    pub(super) mime: String,
    pub(super) bytes: Vec<u8>,
}

/// `at + by`, or the end of time.
pub(super) fn later(at: Timestamp, by: SignedDuration) -> Timestamp {
    at.checked_add(by).unwrap_or(Timestamp::MAX)
}

pub(super) fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

impl State {
    pub(super) fn new() -> Self {
        Self {
            offset: SignedDuration::ZERO,
            access_ttl: SignedDuration::from_mins(15),
            unreachable: false,
            reject_turnstile: false,
            sign_in_options: FakeSignInOptions::Turnstile(true),
            users: Vec::new(),
            codes: HashMap::new(),
            sessions: HashMap::new(),
            access_tokens: HashMap::new(),
            refresh_tokens: HashMap::new(),
            avatars: HashMap::new(),
            components: HashMap::new(),
            announcements: Vec::new(),
            seat_announcements: Vec::new(),
            failures: HashMap::new(),
            answer_delays: HashMap::new(),
            requests: Vec::new(),
            releases: Vec::new(),
            minimum: HashMap::new(),
            sabotage: None,
            monitoring: super::monitoring::Monitoring::default(),
            monitor_plugins: Vec::new(),
            deliveries: Vec::new(),
            feedback: Vec::new(),
            feedback_chunk_failure: None,
            pages: super::pages::Pages::default(),
            developers: HashMap::new(),
            applications: HashMap::new(),
            store_open: false,
            web: super::web_sign_in::WebSignIns::default(),
            passkeys: super::passkeys::Passkeys::default(),
        }
    }

    pub(super) fn now(&self) -> Timestamp {
        later(Timestamp::now(), self.offset)
    }

    pub(super) fn advance(&mut self, by: SignedDuration) {
        self.offset = self.offset.saturating_add(by);
    }

    pub(super) fn user(&self, id: &str) -> Option<&User> {
        self.users.iter().find(|user| user.id == id)
    }

    pub(super) fn user_mut(&mut self, id: &str) -> Option<&mut User> {
        self.users.iter_mut().find(|user| user.id == id)
    }

    pub(super) fn user_by_email(&self, email: &str) -> Option<&User> {
        let email = normalize_email(email);
        self.users.iter().find(|user| user.email == email)
    }

    pub(super) fn user_id_by_email(&self, email: &str) -> Option<String> {
        self.user_by_email(email).map(|user| user.id.clone())
    }

    pub(super) fn revoke_sessions(&mut self, user_id: &str, reason: &'static str) {
        for session in self.sessions.values_mut() {
            if session.user_id == user_id {
                session.revoke(reason);
            }
        }
    }
}
