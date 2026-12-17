//! An in-process stand-in for the account server, for tests and development: a real
//! HTTP/1.1 server on a loopback port, with everything in memory, that speaks the backend's
//! `/v1` API (its `docs/api.md`) through the same wire types the daemon reads.
//!
//! Tests drive it through its methods: read the email codes it "sends", create people, move
//! its clock, ban people, make it unreachable, or have a path fail once.

mod accounts;
mod claude_versions;
mod deliveries;
mod developers;
mod failure;
mod feedback;
mod github;
mod http;
mod mailbox_proxies;
mod mailbox_renewals;
mod monitoring;
mod options;
mod page_bundle;
mod page_uploads;
mod pages;
mod passkeys;
mod plugin_tokens;
mod plugins;
mod profile;
mod random;
mod releases;
mod routes;
mod seat_plans;
mod session;
mod state;
mod turnstile;
mod web_sign_in;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::Announcement;
use ed25519_dalek::SigningKey;
use jiff::{SignedDuration, Timestamp};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

pub use self::claude_versions::FakeClaudeVersion;
pub use self::deliveries::FakeDelivery;
pub use self::feedback::FakeFeedback;
pub use self::github::{
    FAKE_REPOSITORY, FakeGitHub, FakeGitHubFailure, FakeGitHubRequest, FakeHost, FakeSigner,
};
pub use self::mailbox_proxies::FakeMailboxProxy;
pub use self::monitoring::FakeMonitoringReport;
pub use self::options::FakeSignInOptions;
pub use self::pages::FakeSharePage;
pub use self::plugins::{FakeMonitorPlugin, package as plugin_package};
pub use self::seat_plans::FakeSeatPlan;
use self::state::{State, User, normalize_email};
pub use self::web_sign_in::FakeWebSignIn;
use super::config::ServerConfig;
use super::keys::SigningKeys;
use super::signed::ManifestComponent;

/// The token the fake's Turnstile page hands out; any non-empty token passes, and none is
/// needed while [`FakeSignInOptions::Turnstile`] is `false`.
pub const TURNSTILE_TOKEN: &str = "fake-turnstile-token";
const SEED: [u8; 32] = *b"claude-manager fake server key!!";
const RELEASE_SEED: [u8; 32] = *b"claude-manager fake release key!";

/// The fake account server. It stops when dropped.
pub struct FakeAccountServer {
    shared: Arc<Shared>,
    address: SocketAddr,
    stop: CancellationToken,
    task: Option<JoinHandle<()>>,
}

struct Shared {
    state: Mutex<State>,
    key: SigningKey,
    key_id: String,
    /// Signs releases, as the offline release key does.
    release_key: SigningKey,
    /// `http://127.0.0.1:<port>`, for download addresses.
    origin: String,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A request as the fake saw it; bodies and tokens are never kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedRequest {
    pub method: String,
    /// Without the query.
    pub path: String,
    pub query: Option<String>,
    /// Whether it carried an `Authorization: Bearer` token (valid or not).
    pub authorized: bool,
    /// `Range`.
    pub range: Option<String>,
    /// `X-CM-Device`.
    pub device: Option<String>,
    /// `X-CM-Platform`.
    pub platform: Option<String>,
    /// `Accept-Language`.
    pub language: Option<String>,
}

/// A component the signed manifest lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FakeComponent {
    pub id: String,
    /// `linux-image`, …
    pub kind: String,
    pub version: String,
    pub url: String,
    pub size: u64,
    /// Lowercase hex digests; the client checks the strongest one present.
    pub sha512: Option<String>,
    pub sha256: Option<String>,
    pub raw_sha512: Option<String>,
    /// Further fields, written next to the others.
    pub extra: BTreeMap<String, Value>,
}

impl FakeAccountServer {
    /// Starts on a free loopback port, with no users.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port is free");
        let address = listener.local_addr().expect("the listener has an address");
        let key = SigningKey::from_bytes(&SEED);
        let key_id = super::keys::key_id(&key.verifying_key().to_bytes());
        let shared = Arc::new(Shared {
            state: Mutex::new(State::new()),
            key,
            key_id,
            release_key: SigningKey::from_bytes(&RELEASE_SEED),
            origin: format!("http://{address}"),
        });
        let stop = CancellationToken::new();
        let task = tokio::spawn(http::serve(listener, Arc::clone(&shared), stop.clone()));
        Self {
            shared,
            address,
            stop,
            task: Some(task),
        }
    }

    pub fn url(&self) -> Url {
        Url::parse(&format!("http://{}/", self.address)).expect("a socket address is a URL host")
    }

    /// The server's URL and the key its documents verify with.
    pub fn config(&self) -> ServerConfig {
        let keys = SigningKeys::single(self.public_key()).expect("the fake's key is valid");
        ServerConfig::new(self.url().as_str(), keys).expect("loopback HTTP is allowed")
    }

    /// As [`Self::config`], reaching the server at another address of this computer (say,
    /// `http://localhost:<port>`).
    pub fn config_at(&self, url: &str) -> ServerConfig {
        let keys = SigningKeys::single(self.public_key()).expect("the fake's key is valid");
        ServerConfig::new(url, keys).expect("loopback HTTP is allowed")
    }

    /// The key the fake's releases verify with.
    pub fn release_keys(&self) -> SigningKeys {
        SigningKeys::single(self.shared.release_key.verifying_key().to_bytes())
            .expect("the fake's release key is valid")
    }

    /// Publishes `bytes` as `version` for `platform`, signed with the release key (or, with
    /// `by_server`, wrongly with the server's own key).
    pub fn publish_release(
        &self,
        platform: &str,
        version: &str,
        bytes: Vec<u8>,
        notes: &str,
        by_server: bool,
    ) {
        let mut state = self.lock();
        let key = if by_server {
            &self.shared.key
        } else {
            &self.shared.release_key
        };
        let document = releases::sign(key, version, platform, &bytes, state.now());
        state.releases.retain(|release| {
            !(release.platform == platform && release.version.to_string() == version)
        });
        state.releases.push(releases::Release {
            platform: platform.to_owned(),
            version: crate::update::version::Version::parse(version).expect("a plain version"),
            file: releases::file_name(version, platform),
            bytes: Arc::new(bytes),
            notes: notes.to_owned(),
            document,
            published: true,
        });
    }

    /// The minimum version for `platform`; below it the account endpoints answer 426.
    pub fn set_minimum(&self, platform: &str, version: Option<&str>) {
        let mut state = self.lock();
        match version {
            Some(version) => state
                .minimum
                .insert(platform.to_owned(), version.to_owned()),
            None => state.minimum.remove(platform),
        };
    }

    /// The next download ends after `length` bytes.
    pub fn cut_next_download(&self, length: usize) {
        self.lock().sabotage = Some(releases::Sabotage::CutAfter(length));
    }

    /// The next download serves bytes that differ from the signed release.
    pub fn tamper_next_download(&self) {
        self.lock().sabotage = Some(releases::Sabotage::Tamper);
    }

    /// The id of the key the fake signs with, as the real server derives it.
    pub fn key_id(&self) -> String {
        self.shared.key_id.clone()
    }

    /// The key as a key file line (`CM_SERVER_KEYS`), for programs started by tests.
    pub fn key_list(&self) -> String {
        format!("{} {}\n", self.key_id(), STANDARD.encode(self.public_key()))
    }

    /// Stops answering and waits until the port is closed.
    pub async fn shutdown(mut self) {
        self.stop.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }

    /// The fake's clock: real time moved by [`advance`](Self::advance).
    pub fn now(&self) -> Timestamp {
        self.lock().now()
    }

    pub fn advance(&self, by: SignedDuration) {
        self.lock().advance(by);
    }

    /// The last email code sent to `email`, for any purpose.
    pub fn code_for(&self, email: &str) -> Option<String> {
        session::latest_code(&self.lock(), email)
    }

    /// A registered user, ready to log in. Returns the user's id. Panics if the email is
    /// taken.
    pub fn create_user(&self, email: &str) -> String {
        let mut state = self.lock();
        let email = normalize_email(email);
        assert!(state.user_by_email(&email).is_none(), "{email} exists");
        let id = uuid::Uuid::new_v4().to_string();
        state.users.push(User {
            id: id.clone(),
            username: session::default_username(&email),
            email,
            avatar_id: None,
            banned: false,
            team_browser: false,
            accounts: Vec::new(),
        });
        id
    }

    pub fn set_announcements(&self, announcements: Vec<Announcement>) {
        self.lock().announcements = announcements;
    }

    pub fn set_seat_announcements(&self, announcements: Vec<Announcement>) {
        self.lock().seat_announcements = announcements;
    }

    /// What the manifest for `platform` (`macos-arm64`, `windows-x64`) lists.
    pub fn set_components(&self, platform: &str, components: Vec<FakeComponent>) {
        let components = components.into_iter().map(manifest_component).collect();
        self.lock()
            .components
            .insert(platform.to_owned(), components);
    }

    /// Blocks the user and ends their sessions. Panics for unknown emails.
    pub fn ban(&self, email: &str) {
        let mut state = self.lock();
        let id = known(&state, email);
        session::ban(&mut state, &id);
    }

    /// Ends the user's sessions: access tokens stop working, refresh tokens are revoked.
    pub fn revoke_sessions(&self, email: &str) {
        let mut state = self.lock();
        let id = known(&state, email);
        state.revoke_sessions(&id, "admin");
    }

    /// How long access tokens last (15 minutes unless changed).
    pub fn set_access_ttl(&self, ttl: SignedDuration) {
        self.lock().access_ttl = ttl;
    }

    /// While set, every connection closes without an answer.
    pub fn set_unreachable(&self, unreachable: bool) {
        self.lock().unreachable = unreachable;
    }

    /// The next request to exactly `path` (no query) fails with `code`.
    pub fn fail_next(&self, path: &str, code: &str) {
        self.lock()
            .failures
            .entry(path.to_owned())
            .or_default()
            .push_back(code.to_owned());
    }

    /// Requests to exactly `path` take effect at once but are answered only `delay` later, as
    /// over a slow network; `None` answers them at once again.
    pub fn delay_answers(&self, path: &str, delay: Option<std::time::Duration>) {
        let mut state = self.lock();
        match delay {
            Some(delay) => state.answer_delays.insert(path.to_owned(), delay),
            None => state.answer_delays.remove(path),
        };
    }

    /// Every bug report started, oldest first, with what arrived of its attachments.
    pub fn feedback(&self) -> Vec<FakeFeedback> {
        self.lock().feedback.clone()
    }

    /// After `successes` more chunks of bug reports arrive, the next one fails with `internal`.
    pub fn fail_feedback_chunk_after(&self, successes: u32) {
        self.lock().feedback_chunk_failure = Some(successes);
    }

    /// Every share page, oldest first, with its files as unpacked.
    pub fn share_pages(&self) -> Vec<FakeSharePage> {
        self.lock().pages.pages.clone()
    }

    /// Page uploads started and not yet used or dropped.
    pub fn unfinished_page_uploads(&self) -> usize {
        self.lock().pages.unfinished()
    }

    /// Turns the page `id` off as staff do: only they can turn it on again.
    pub fn lock_share_page(&self, id: &str) {
        let mut state = self.lock();
        let page = state
            .pages
            .pages
            .iter_mut()
            .find(|page| page.id == id)
            .expect("the fake has this page");
        page.enabled = false;
        page.locked = true;
    }

    /// How many bytes all of `email`'s pages may take together.
    pub fn set_page_quota(&self, email: &str, bytes: u64) {
        let mut state = self.lock();
        let user = known(&state, email);
        state.pages.quotas.insert(user, bytes);
    }

    /// Makes `email` a developer at the store, shown as `name`, approving their application.
    pub fn make_developer(&self, email: &str, name: &str) {
        let mut state = self.lock();
        let user = known(&state, email);
        developers::approve(&mut state, user, name);
    }

    /// Opens the store to everyone signed in, or closes it again (`GET /v1/store/status`,
    /// `POST /v1/store/plugins/{slug}/token`).
    pub fn set_store_open(&self, open: bool) {
        self.lock().store_open = open;
    }

    /// How many pages each person may have.
    pub fn set_max_pages(&self, max: u32) {
        self.lock().pages.max_pages = Some(max);
    }

    /// While set, every Turnstile token is refused.
    pub fn reject_turnstile(&self, reject: bool) {
        self.lock().reject_turnstile = reject;
    }

    /// The user's registered accounts as `(id, name)`, in registration order.
    pub fn accounts(&self, email: &str) -> Vec<(String, String)> {
        self.lock()
            .user_by_email(email)
            .map(|user| {
                user.accounts
                    .iter()
                    .map(|account| (account.id.clone(), account.name.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The Claude sign-ins listed as team-managed seats (all of them replaced).
    pub fn set_monitored_mailboxes(&self, emails: &[&str]) {
        self.lock().monitoring.mailboxes =
            emails.iter().map(|email| normalize_email(email)).collect();
    }

    /// Listed mailboxes whose monitoring is turned off (all of them replaced): they are seats
    /// for copying, but not reported.
    pub fn set_unmonitored_mailboxes(&self, emails: &[&str]) {
        self.lock().monitoring.unmonitored =
            emails.iter().map(|email| normalize_email(email)).collect();
    }

    /// Whether the company lets the user `email` export and import copies of seats; off by
    /// default. Takes effect with the user's next list.
    pub fn set_seat_copy_allowed(&self, email: &str, allowed: bool) {
        let mut state = self.lock();
        let Some(id) = state.user_by_email(email).map(|user| user.id.clone()) else {
            panic!("no user {email}");
        };
        if allowed {
            state.monitoring.copy_allowed.insert(id);
        } else {
            state.monitoring.copy_allowed.remove(&id);
        }
    }

    /// Turns the team browser of the user `email` on or off, as staff do in the console; off by
    /// default. The app learns of it with its next profile.
    pub fn set_team_browser(&self, email: &str, is_on: bool) {
        let mut state = self.lock();
        let Some(id) = state.user_by_email(email).map(|user| user.id.clone()) else {
            panic!("no user {email}");
        };
        if let Some(user) = state.user_mut(&id) {
            user.team_browser = is_on;
        }
    }

    /// `false` to act as a server from before `restricted`, whose list leaves it out.
    pub fn set_monitoring_sends_restricted(&self, sends: bool) {
        self.lock().monitoring.sends_restricted = sends;
    }

    /// `true` to answer `GET /v1/monitoring` with 404, as a server without the list does.
    pub fn set_monitoring_list_missing(&self, is_missing: bool) {
        self.lock().monitoring.is_list_missing = is_missing;
    }

    /// The receivers' plugins (all of them replaced), in upload order.
    pub fn set_monitor_plugins(&self, plugins: Vec<FakeMonitorPlugin>) {
        self.lock().monitor_plugins = plugins;
    }

    /// How often clients are told to fetch the list again.
    pub fn set_monitoring_refresh(&self, seconds: u64) {
        self.lock().monitoring.refresh_seconds = seconds;
    }

    /// `false` to act as a server from before usage readings, which refuses any report that
    /// has `usage` without saying why.
    pub fn set_monitoring_takes_usage(&self, takes: bool) {
        self.lock().monitoring.takes_usage = takes;
    }

    /// `false` to act as a server from before Claude Code versions, which refuses any report
    /// that has `claude` without saying why.
    pub fn set_monitoring_takes_claude(&self, takes: bool) {
        self.lock().monitoring.takes_claude = takes;
    }

    /// `false` to act as a server from before refusals by Claude's safeguards, which refuses any
    /// report whose events have a `category` without saying why.
    pub fn set_monitoring_takes_refusals(&self, takes: bool) {
        self.lock().monitoring.takes_refusals = takes;
    }

    /// The next `count` reports with usage readings are stored but answered with an error,
    /// as when the answer is lost on its way back.
    pub fn lose_monitoring_answers(&self, count: usize) {
        self.lock().monitoring.lost_answers = count;
    }

    /// The salt the list's hashes are made with.
    pub fn monitoring_salt(&self) -> String {
        self.lock().monitoring.salt().to_owned()
    }

    /// `sha256(salt + ":" + address)` as the list carries it.
    pub fn monitoring_hash(&self, email: &str) -> String {
        monitoring::hash(self.lock().monitoring.salt(), email)
    }

    /// Every `POST /v1/monitoring/events` taken, bodies included, oldest first.
    pub fn monitoring_reports(&self) -> Vec<FakeMonitoringReport> {
        self.lock().monitoring.reports.clone()
    }

    /// An admin's upload of an account copy for `email` on `platform`; returns its id.
    pub fn add_delivery(
        &self,
        email: &str,
        platform: &str,
        file_name: &str,
        bytes: Vec<u8>,
        password: &str,
    ) -> String {
        let mut state = self.lock();
        let user = known(&state, email);
        let delivery = deliveries::Delivery::new(user, platform, file_name, bytes, password);
        let id = delivery.id.clone();
        state.deliveries.push(delivery);
        id
    }

    /// A managed-account record naming `account`, as if a delivery had become it; for
    /// checking that the app takes proxies only for accounts that really came that way.
    pub fn add_managed_account(&self, email: &str, account: &str) -> String {
        let mut state = self.lock();
        let user = known(&state, email);
        let mut delivery = deliveries::Delivery::new(user, "macos-arm64", "-", Vec::new(), "-");
        delivery.status = "imported".to_owned();
        delivery.account_id = Some(account.to_owned());
        delivery.account_name = Some("-".to_owned());
        delivery.bytes = None;
        delivery.password = None;
        let id = delivery.id.clone();
        state.deliveries.push(delivery);
        id
    }

    pub fn delivery(&self, id: &str) -> Option<FakeDelivery> {
        self.lock()
            .deliveries
            .iter()
            .find(|delivery| delivery.id == id)
            .map(deliveries::Delivery::snapshot)
    }

    /// The admin sets a managed account's proxy, which bumps its revision.
    pub fn set_delivery_proxy(
        &self,
        id: &str,
        host: &str,
        port: u16,
        credentials: Option<(&str, &str)>,
    ) {
        let mut state = self.lock();
        let delivery = state
            .deliveries
            .iter_mut()
            .find(|delivery| delivery.id == id)
            .unwrap_or_else(|| panic!("no delivery {id}"));
        let mut proxy = serde_json::json!({"host": host, "port": port});
        if let Some((username, password)) = credentials {
            proxy["username"] = username.into();
            proxy["password"] = password.into();
        }
        delivery.proxy = Some(proxy);
        delivery.revision += 1;
    }

    /// The archive password claims of the delivery hand out from now on.
    pub fn set_delivery_password(&self, id: &str, password: &str) {
        let mut state = self.lock();
        if let Some(delivery) = state
            .deliveries
            .iter_mut()
            .find(|delivery| delivery.id == id)
        {
            delivery.password = Some(password.to_owned());
        }
    }

    /// Every request so far, oldest first.
    pub fn requests(&self) -> Vec<RecordedRequest> {
        self.lock().requests.clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.lock()
    }

    fn public_key(&self) -> [u8; 32] {
        self.shared.key.verifying_key().to_bytes()
    }
}

impl std::fmt::Debug for FakeAccountServer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("FakeAccountServer")
            .field("address", &self.address)
            .finish_non_exhaustive()
    }
}

impl Drop for FakeAccountServer {
    fn drop(&mut self) {
        self.stop.cancel();
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

fn known(state: &State, email: &str) -> String {
    state
        .user_id_by_email(email)
        .unwrap_or_else(|| panic!("no user {email}"))
}

fn manifest_component(component: FakeComponent) -> ManifestComponent {
    ManifestComponent {
        id: component.id,
        kind: component.kind,
        version: component.version,
        url: component.url,
        size: component.size,
        sha512: component.sha512,
        sha256: component.sha256,
        raw_sha512: component.raw_sha512,
        extra: component.extra,
    }
}
