//! Signing in to Claude Manager, which accounts need to start. The daemon talks to the
//! account server on its clients' behalf; clients never see its tokens. Once signed in, the
//! app works however long the server can't be reached. See the backend's `docs/design.md`
//! and `docs/api.md`, and `docs/membership.md` here.

mod avatar;
pub(crate) mod client;
mod config;
pub(crate) mod device;
mod ended;
mod errors;
mod exchange;
#[cfg(feature = "fake")]
pub mod fake;
mod files;
mod flows;
mod follow;
mod keys;
mod passkeys;
mod sealed;
mod service;
mod session;
mod sign_out;
pub(crate) mod signed;
mod status;
mod sync;
#[cfg(test)]
#[cfg(feature = "fake")]
mod tests;
mod wake;
mod web;
pub(crate) mod wire;

use std::sync::Arc;
use std::time::Duration;

use cm_model::{Instance, InstanceId, Language, Preferences};
use cm_platform::{Paths, SecretStore};
use cm_proto::{
    ApiError, AuthState, AuthStatus, RegisterAccount, SendAuthCode, ServerInfo, SetAvatar, SignIn,
    SignInOptions, UpdateProfile,
};
use serde::de::DeserializeOwned;
use tokio::sync::watch;

pub(crate) use config::read_key_file;
pub use config::{ServerConfig, ServerConfigError};
pub(crate) use errors::{Failed, ServerError, unreachable as errors_unreachable};
pub(crate) use files::{read as read_private, remove as remove_private, write as write_private};
pub(crate) use follow::follow;
pub(crate) use keys::SignatureError;
pub use keys::{KeyError, SigningKeys};

use self::client::{Http, LanguageFn};
use self::service::{AuthFiles, Remote, RemoteParts};
use self::session::SessionStore;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// How long stopping waits for the sign-in to be saved.
const SAVE_BEFORE_STOP: Duration = Duration::from_secs(10);

/// Whether starting accounts needs a Claude Manager sign-in.
#[derive(Debug, Clone)]
// Made once per daemon; boxing the configuration would only complicate its callers.
#[allow(clippy::large_enum_variant)]
pub enum Membership {
    /// Signing in to the account server is required.
    Server(ServerConfig),
    /// Nothing is checked and nothing comes from a server: for tests of other features.
    #[cfg(feature = "fake")]
    Unchecked,
}

impl Default for Membership {
    fn default() -> Self {
        Self::Server(
            ServerConfig::built_in().expect("this build's account server configuration is valid"),
        )
    }
}

/// How often the daemon talks to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Intervals {
    /// Between refreshes of the profile and the accounts (30 minutes).
    pub refresh: Duration,
    /// Between readings of the profile alone, for switches staff turn in the console such as
    /// the team browser (five minutes). None of its own when not shorter than `refresh`.
    pub profile: Duration,
    /// Between attempts while the server can't be reached.
    pub retry: Duration,
    /// Between checks of whether someone is still signed in, and tries at saving a renewed
    /// sign-in the secret store refused.
    pub tick: Duration,
    /// How long a request may take before it counts as unanswered (30 seconds).
    pub request_limit: Duration,
    /// How long renewing the sign-in waits for the server's answer (90 seconds): the server
    /// forgets the refresh token held as it answers, so an answer given up on costs the
    /// sign-in.
    pub renewal_limit: Duration,
    /// Between checks for a new release of the app (six hours).
    pub updates: Duration,
    /// Between checks for account copies the company delivered and for their proxies (five
    /// minutes).
    pub deliveries: Duration,
    /// Reporting team-managed seats (`docs/monitoring.md`).
    pub monitoring: MonitoringIntervals,
    /// How long a sign-in in the browser waits for the browser to come back (10 minutes).
    pub web_sign_in: Duration,
}

/// How often the reports of team-managed seats go out and Linux's hook files are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitoringIntervals {
    /// Between sends while events wait (10 seconds).
    pub send: Duration,
    /// Between heartbeats while a seat is tracked (60 seconds).
    pub heartbeat: Duration,
    /// The shortest wait between list refreshes the server may ask for (one minute).
    pub refresh_floor: Duration,
    /// Between checks of the hook files in Linux (five minutes).
    pub verify: Duration,
    /// How long a Claude session may run before its silent hook counts as interrupted.
    pub hook_grace: Duration,
}

impl Default for MonitoringIntervals {
    fn default() -> Self {
        Self {
            send: Duration::from_secs(10),
            heartbeat: Duration::from_secs(60),
            refresh_floor: Duration::from_secs(60),
            verify: Duration::from_secs(5 * 60),
            hook_grace: Duration::from_secs(60),
        }
    }
}

impl Default for Intervals {
    fn default() -> Self {
        Self {
            refresh: Duration::from_secs(30 * 60),
            profile: Duration::from_secs(5 * 60),
            retry: Duration::from_secs(60),
            tick: Duration::from_secs(10),
            request_limit: Duration::from_secs(30),
            renewal_limit: Duration::from_secs(90),
            updates: Duration::from_secs(6 * 60 * 60),
            deliveries: Duration::from_secs(5 * 60),
            monitoring: MonitoringIntervals::default(),
            web_sign_in: Duration::from_secs(10 * 60),
        }
    }
}

/// What the sign-in needs from the rest of the daemon.
pub(crate) struct AuthSetup<'a> {
    pub(crate) paths: &'a Paths,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) store: StoreHandle,
    pub(crate) events: EventBus,
    pub(crate) preferences: watch::Receiver<Preferences>,
}

pub(crate) struct Auth {
    /// `None` when membership is not checked.
    remote: Option<Remote>,
    /// The version the server requires at least, once it said this one is too old.
    minimum: Arc<watch::Sender<Option<String>>>,
    /// Seats this user may not copy, and imported copies of them (`crate::seat_copies`).
    copies: crate::seat_copies::SeatCopies,
    /// The signed-in person's team browser switch (`Me::team_browser`); off while nobody is.
    team_browser: Arc<watch::Sender<bool>>,
}

impl Auth {
    pub(crate) async fn open(membership: Membership, setup: AuthSetup<'_>) -> Arc<Self> {
        // Only fake builds have another kind of membership.
        #[cfg_attr(not(feature = "fake"), allow(clippy::infallible_destructuring_match))]
        let config = match membership {
            Membership::Server(config) => config,
            #[cfg(feature = "fake")]
            Membership::Unchecked => {
                tracing::warn!("membership is not checked (tests only)");
                return Arc::new(Self {
                    remote: None,
                    minimum: Arc::new(watch::Sender::new(None)),
                    copies: crate::seat_copies::SeatCopies::default(),
                    team_browser: Arc::new(watch::Sender::new(false)),
                });
            }
        };
        if config.keys().is_empty() {
            tracing::error!("this build trusts no account server key; nothing can start");
        }
        let folder = setup.paths.data_dir().join("auth");
        let device_id = match device::load_or_create_id(&folder.join("device-id")) {
            Ok(id) => id,
            Err(error) => {
                tracing::error!(%error, "could not keep this computer's id; using a new one");
                uuid::Uuid::new_v4()
            }
        };
        let device = device::describe(device_id);
        let minimum = Arc::new(watch::Sender::new(None));
        let team_browser = Arc::new(watch::Sender::new(false));
        let interface_language = interface_language(setup.preferences);
        let http = Http::new(
            config.clone(),
            device.id.clone(),
            server_language(Arc::clone(&interface_language)),
        )
        .expect("the HTTPS client builds with the bundled roots");
        let remote = Remote::open(RemoteParts {
            http,
            device,
            sessions: SessionStore::new(setup.secrets),
            store: setup.store,
            events: setup.events,
            files: AuthFiles {
                state: folder.join("state.json"),
                avatar: setup.paths.cache_dir().join("auth").join("avatar.json"),
                ended: folder.join("ended.json"),
            },
            intervals: config.intervals(),
            clock: Arc::new(std::time::SystemTime::now),
            minimum: Arc::clone(&minimum),
            team_browser: Arc::clone(&team_browser),
            interface_language,
        })
        .await;
        remote.publish();
        Arc::new(Self {
            remote: Some(remote),
            minimum,
            copies: crate::seat_copies::SeatCopies::default(),
            team_browser,
        })
    }

    /// Lets everything start; for tests of other features.
    #[cfg(test)]
    pub(crate) fn unchecked() -> Arc<Self> {
        Arc::new(Self {
            remote: None,
            minimum: Arc::new(watch::Sender::new(None)),
            copies: crate::seat_copies::SeatCopies::default(),
            team_browser: Arc::new(watch::Sender::new(false)),
        })
    }

    /// Seats this user may not copy, and imported copies of them.
    pub(crate) fn copies(&self) -> &crate::seat_copies::SeatCopies {
        &self.copies
    }

    /// Whether the company turned the team browser on for whoever is signed in: as last heard
    /// from the server, kept across restarts, and off while nobody is signed in.
    pub(crate) fn team_browser(&self) -> watch::Receiver<bool> {
        self.team_browser.subscribe()
    }

    pub(crate) fn status(&self) -> AuthStatus {
        match &self.remote {
            Some(remote) => remote.status(),
            None => AuthStatus {
                state: AuthState::SignedIn,
                user: None,
                offline_since: None,
                server: ServerInfo {
                    url: String::new(),
                    turnstile_url: String::new(),
                },
                announcements: Vec::new(),
                web_sign_in: None,
                ended: None,
            },
        }
    }

    pub(crate) async fn sign_in_options(&self) -> Result<SignInOptions, ApiError> {
        Ok(self.remote()?.sign_in_options().await)
    }

    pub(crate) async fn send_code(&self, params: SendAuthCode) -> Result<(), ApiError> {
        self.remote()?.send_code(params).await
    }

    pub(crate) async fn register(&self, params: RegisterAccount) -> Result<AuthStatus, ApiError> {
        self.remote()?.register(params).await
    }

    pub(crate) async fn login(&self, params: SignIn) -> Result<AuthStatus, ApiError> {
        self.remote()?.login(params).await
    }

    pub(crate) async fn logout(&self) -> Result<AuthStatus, ApiError> {
        Ok(self.remote()?.logout().await)
    }

    pub(crate) async fn update_profile(
        &self,
        params: UpdateProfile,
    ) -> Result<AuthStatus, ApiError> {
        self.remote()?.update_profile(params).await
    }

    pub(crate) async fn set_avatar(&self, params: SetAvatar) -> Result<AuthStatus, ApiError> {
        self.remote()?.set_avatar(params).await
    }

    pub(crate) async fn remove_avatar(&self) -> Result<AuthStatus, ApiError> {
        self.remote()?.remove_avatar().await
    }

    /// Whether `instance` may start now: someone is signed in, this version is still
    /// supported, and the account is not a copy this user may not run.
    pub(crate) fn permit(&self, instance: &Instance) -> Result<(), ApiError> {
        if let Some(minimum) = self.required_minimum() {
            return Err(update_required(&minimum));
        }
        self.copies.permit(instance.id)?;
        self.require_signed_in()
    }

    /// Fails with `auth_required` while nobody is signed in (never without a server).
    pub(crate) fn require_signed_in(&self) -> Result<(), ApiError> {
        match &self.remote {
            Some(remote) => remote.permit(),
            None => Ok(()),
        }
    }

    pub(crate) async fn rename_account(&self, id: InstanceId, name: &str) {
        if let Some(remote) = &self.remote {
            remote.rename_account(id, name).await;
        }
    }

    pub(crate) async fn remove_account(&self, id: InstanceId) {
        if let Some(remote) = &self.remote {
            remote.remove_account(id).await;
        }
    }

    /// Before the daemon stops: one last try at saving a renewed sign-in the secret store
    /// refused, or the next start presents a refresh token the server has forgotten.
    pub(crate) async fn before_stop(&self) {
        let Some(remote) = &self.remote else {
            return;
        };
        match tokio::time::timeout(SAVE_BEFORE_STOP, remote.save_before_stop()).await {
            Ok(true) => {}
            Ok(false) => tracing::error!(
                "could not save the renewed sign-in; the next start asks to sign in again"
            ),
            Err(_) => tracing::warn!("saving the sign-in took too long; stopping anyway"),
        }
    }

    /// Accounts appeared (created, restored or imported): sync soon, which registers them.
    pub(crate) fn accounts_changed(&self) {
        if let Some(remote) = &self.remote {
            remote.wake();
        }
    }

    /// The server's answer to "is there a newer release", or `None` without a server.
    pub(crate) async fn updates(
        &self,
        platform: &str,
        version: &str,
    ) -> Option<Result<wire::UpdatesAnswer, ApiError>> {
        let remote = self.remote.as_ref()?;
        let call = client::Call::get(format!("/v1/updates?platform={platform}&version={version}"));
        let token = remote.current_access().await;
        Some(
            remote
                .public(call, token.as_deref().map(String::as_str))
                .await,
        )
    }

    /// Where the server is and the keys releases verify with; `None` without a server.
    pub(crate) fn server(&self) -> Option<&ServerConfig> {
        self.remote.as_ref().map(|remote| remote.http.config())
    }

    /// The minimum version the server asks for, while this version is below it.
    pub(crate) fn required_minimum(&self) -> Option<String> {
        self.minimum.borrow().clone().filter(|minimum| {
            crate::update::version::is_below(crate::update::version::Version::current(), minimum)
        })
    }

    /// The server said which version it requires at least (`None`: none).
    pub(crate) fn set_minimum(&self, minimum: Option<String>) {
        self.minimum.send_if_modified(|current| {
            let is_changed = *current != minimum;
            *current = minimum;
            is_changed
        });
    }

    pub(crate) fn watch_minimum(&self) -> watch::Receiver<Option<String>> {
        self.minimum.subscribe()
    }

    /// A request on behalf of whoever is signed in, renewing the sign-in as other calls do;
    /// `invalid_request` without a server.
    pub(crate) async fn authed<T: DeserializeOwned>(
        &self,
        call: client::Call,
    ) -> Result<T, ApiError> {
        self.remote()?.authed(call).await
    }

    /// As [`Self::authed`], for an answer that is not JSON: its bytes as they came.
    pub(crate) async fn authed_bytes(&self, call: client::Call) -> Result<Vec<u8>, ApiError> {
        self.remote()?
            .authed_answer(call)
            .await
            .map(|answer| answer.bytes)
    }

    /// A request without the sign-in's token, for what the server gives every computer (the
    /// plugin store's blocklist): its answer's bytes as they came.
    pub(crate) async fn public_bytes(&self, call: client::Call) -> Result<Vec<u8>, ApiError> {
        self.remote()?
            .public_answer(call, None)
            .await
            .map(|answer| answer.bytes)
    }

    /// As [`Self::authed_bytes`], keeping the server's own error code and parameters.
    pub(crate) async fn authed_detailed(&self, call: client::Call) -> Result<Vec<u8>, Refusal> {
        self.remote()
            .map_err(Refusal::local)?
            .authed_detailed(call)
            .await
            .map(|answer| answer.bytes)
    }

    /// As [`Self::authed_bytes`], with all the server said when it refused.
    pub(crate) async fn authed_whole(&self, call: client::Call) -> Result<Vec<u8>, Failed> {
        self.remote()
            .map_err(Failed::Unsent)?
            .authed_whole(call)
            .await
            .map(|answer| answer.bytes)
    }

    /// As [`Self::authed`], for a download whose body is read as it arrives; `from` asks for
    /// the rest of a partial one.
    pub(crate) async fn authed_stream(
        &self,
        path: &str,
        from: u64,
    ) -> Result<reqwest::Response, ApiError> {
        self.remote()?.authed_stream(path, from).await
    }

    /// The keys the account server signs with; `None` without a server.
    pub(crate) fn server_keys(&self) -> Option<&SigningKeys> {
        self.server().map(ServerConfig::keys)
    }

    pub(crate) fn is_signed_in(&self) -> bool {
        self.remote.as_ref().is_some_and(Remote::is_signed_in)
    }

    /// Who is signed in: `None` when nobody is, `Some(None)` until the server has said who.
    pub(crate) fn signed_in_user(&self) -> Option<Option<String>> {
        self.remote.as_ref().and_then(Remote::signed_in_user)
    }

    /// Bumped whenever the published status changes (sign-in and sign-out among it).
    pub(crate) fn watch_changes(&self) -> Option<watch::Receiver<u64>> {
        self.remote
            .as_ref()
            .map(|remote| remote.changes.subscribe())
    }

    /// An access token for the phone relay's socket other than `stale`, one the relay just
    /// refused; asking with `stale` renews the sign-in, which signs out when the server ended
    /// it.
    pub(crate) async fn relay_access(
        &self,
        stale: Option<&str>,
    ) -> Result<zeroize::Zeroizing<String>, ApiError> {
        self.remote()?.access(stale).await
    }

    /// What this computer is called at the server, without a server `None`.
    pub(crate) fn device_name(&self) -> Option<String> {
        self.remote
            .as_ref()
            .map(|remote| remote.device.name.clone())
    }

    /// This computer's id (`X-CM-Device`), without a server `None`.
    pub(crate) fn device_id(&self) -> Option<String> {
        self.remote.as_ref().map(|remote| remote.device.id.clone())
    }

    pub(crate) fn intervals(&self) -> Option<Intervals> {
        self.remote.as_ref().map(|remote| remote.intervals)
    }

    /// `body` sealed with the sign-in's state key for `domain`; `None` while signed out.
    pub(crate) fn seal(&self, domain: &str, body: &[u8]) -> Option<Vec<u8>> {
        let remote = self.remote.as_ref()?;
        let inner = remote.lock();
        let key = inner.state_key.as_ref().filter(|_| inner.signed_in)?;
        Some(sealed::seal_bytes(key, domain, body))
    }

    /// What [`Self::seal`] sealed for `domain` under this sign-in, if its seal holds.
    pub(crate) fn unseal(&self, domain: &str, bytes: &[u8]) -> Option<Vec<u8>> {
        let remote = self.remote.as_ref()?;
        let inner = remote.lock();
        let key = inner.state_key.as_ref().filter(|_| inner.signed_in)?;
        sealed::open_bytes(key, domain, bytes)
    }

    fn remote(&self) -> Result<&Remote, ApiError> {
        self.remote
            .as_ref()
            .ok_or_else(|| ApiError::invalid_request("this daemon has no account server"))
    }
}

/// A refused request: what a client would see, and the server's own answer when it gave one.
#[derive(Debug, Clone)]
pub(crate) struct Refusal {
    pub(crate) error: ApiError,
    /// The server's error code, such as `conflict`; `None` when it never answered.
    pub(crate) code: Option<String>,
    pub(crate) params: std::collections::BTreeMap<String, String>,
}

impl Refusal {
    fn local(error: ApiError) -> Self {
        Self {
            error,
            code: None,
            params: std::collections::BTreeMap::new(),
        }
    }

    fn from_server(error: &errors::ServerError) -> Self {
        let (code, params) = match error {
            errors::ServerError::Answer { code, params, .. } => {
                (Some(code.clone()), params.clone())
            }
            _ => (None, std::collections::BTreeMap::new()),
        };
        Self {
            error: errors::api(error),
            code,
            params,
        }
    }

    pub(crate) fn is(&self, code: &str) -> bool {
        self.code.as_deref() == Some(code)
    }

    pub(crate) fn param(&self, key: &str) -> Option<&str> {
        self.params.get(key).map(String::as_str)
    }
}

#[cfg(test)]
impl Refusal {
    /// The refusal a request gets when the server answers `status` with `body`.
    pub(crate) fn answered(status: u16, body: &[u8]) -> Self {
        let status = reqwest::StatusCode::from_u16(status).expect("an HTTP status");
        Self::from_server(&client::failure(status, body))
    }
}

pub(crate) fn update_required(minimum: &str) -> ApiError {
    ApiError::new(
        cm_proto::ErrorCode::UpdateRequired,
        "this version of Claude Manager is no longer supported",
    )
    .with_param("minimumVersion", minimum)
}

/// The language the app speaks.
pub(crate) type InterfaceLanguageFn = Arc<dyn Fn() -> Language + Send + Sync>;

fn interface_language(preferences: watch::Receiver<Preferences>) -> InterfaceLanguageFn {
    Arc::new(move || {
        let preference = preferences.borrow().language;
        preference.resolve(cm_platform::system_locale().as_deref())
    })
}

fn server_language(interface: InterfaceLanguageFn) -> LanguageFn {
    // The server answers in `zh-TW` or `en`: Simplified Chinese readers get the closer one.
    Arc::new(move || match interface() {
        Language::ZhTw | Language::ZhCn => "zh-TW",
        Language::En | Language::Ja => "en",
    })
}
