//! The signed-in state and the plumbing every flow uses: tokens (refreshed one at a time,
//! and only while the result can be saved, since the server rotates refresh tokens and a
//! reused one ends the session), authorized requests, saving the state, and telling clients
//! what changed.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_platform::SecretError;
use cm_proto::{Announcement, ApiError, AuthStatus, ErrorCode, Event};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use tokio::sync::{OwnedMutexGuard, watch};
use tokio::time::Instant;
use zeroize::Zeroizing;

use super::avatar;
use super::client::{Answer, Call, Http, decode};
use super::errors::{self, ServerError};
use super::sealed::{self, Outbox, SavedState};
use super::session::{SessionStore, StoredSession};
use super::wire::{AuthResult, Device, Me, RefreshRequest};
use super::{InterfaceLanguageFn, Intervals};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// Access tokens are renewed this long before the server says they end.
const ACCESS_MARGIN: Duration = Duration::from_secs(30);

pub(crate) struct Remote {
    pub(super) http: Http,
    pub(super) device: Device,
    pub(super) sessions: SessionStore,
    pub(super) store: StoreHandle,
    pub(super) events: EventBus,
    pub(super) files: AuthFiles,
    pub(super) intervals: Intervals,
    pub(super) inner: Mutex<Inner>,
    /// Held by a renewal until its answer is kept, even after whoever asked stopped waiting.
    tokens: Arc<tokio::sync::Mutex<Tokens>>,
    /// Bumped whenever the published status changes, and to ask for a refresh soon.
    pub(super) changes: watch::Sender<u64>,
    pub(super) wakeups: watch::Sender<u64>,
    /// Told when the server answers `update_required`.
    minimum: Arc<watch::Sender<Option<String>>>,
    /// Told whether the signed-in person has the team browser (`Me::team_browser`).
    team_browser: Arc<watch::Sender<bool>>,
    /// The server's latest answer to `/v1/auth/options` was an explicit "no Turnstile", and
    /// no code sent without a token was refused since.
    pub(super) is_turnstile_off: AtomicBool,
    /// The sign-in in the browser that waits or failed.
    pub(super) web: super::web::WebSignIns,
    /// The language the app speaks, for pages the server and the daemon show in the browser.
    pub(super) interface_language: InterfaceLanguageFn,
}

pub(crate) struct AuthFiles {
    pub(crate) state: PathBuf,
    pub(crate) avatar: PathBuf,
}

/// Everything about the sign-in except the tokens.
#[derive(Default)]
pub(super) struct Inner {
    pub(super) signed_in: bool,
    pub(super) me: Option<Me>,
    pub(super) offline_since: Option<Timestamp>,
    pub(super) announcements: Vec<Announcement>,
    pub(super) avatar: Option<avatar::Cached>,
    pub(super) outbox: Outbox,
    pub(super) state_key: Option<Zeroizing<Vec<u8>>>,
    pub(super) published: Option<AuthStatus>,
}

#[derive(Default)]
struct Tokens {
    stored: Option<StoredSession>,
    access: Option<(Zeroizing<String>, Instant)>,
    /// `stored` is a renewal the secret store refused: it still holds the refresh token the
    /// server has since forgotten.
    is_unsaved: bool,
}

/// What becomes of a renewed sign-in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Renewal {
    /// It must outlast the daemon: renew only if it can be saved.
    Kept,
    /// Signing out follows at once: it is never saved.
    Discarded,
}

pub(super) struct RemoteParts {
    pub(super) minimum: Arc<watch::Sender<Option<String>>>,
    pub(super) team_browser: Arc<watch::Sender<bool>>,
    pub(super) interface_language: InterfaceLanguageFn,
    pub(super) http: Http,
    pub(super) device: Device,
    pub(super) sessions: SessionStore,
    pub(super) store: StoreHandle,
    pub(super) events: EventBus,
    pub(super) files: AuthFiles,
    pub(super) intervals: Intervals,
}

impl Remote {
    /// Picks up the sign-in kept in the secret store and the sealed state beside it.
    pub(super) async fn open(parts: RemoteParts) -> Self {
        let config = parts.http.config();
        let server = config.url().to_string();
        let is_ours = |kept_for: &str| kept_for == server || config.is_former(kept_for);
        let stored = match parts.sessions.load().await {
            // A sign-in made at a former address is saved for the current one by the first
            // renewal, which saves the sign-in held before anything else.
            Ok(stored) => stored.and_then(|stored| {
                if stored.server == server {
                    Some(stored)
                } else if config.is_former(&stored.server) {
                    tracing::info!(
                        "the stored sign-in was made at the server's former address; keeping it"
                    );
                    Some(stored.moved_to(server.clone()))
                } else {
                    tracing::warn!(
                        "the stored sign-in belongs to another server; signing out of it"
                    );
                    None
                }
            }),
            Err(error) => {
                tracing::warn!(error = %crate::errors::Chain(&error), "could not read the stored sign-in");
                None
            }
        };
        let mut inner = Inner::default();
        if let Some(stored) = &stored {
            inner.signed_in = true;
            inner.state_key = stored.state_key();
            let saved = inner
                .state_key
                .as_ref()
                .and_then(|key| sealed::load(&parts.files.state, key))
                .filter(|saved| is_ours(&saved.server));
            if let Some(saved) = saved {
                inner.offline_since = saved.offline_since;
                inner.outbox = saved.outbox;
                inner.me = saved.me;
            }
            inner.avatar = avatar::load(&parts.files.avatar).filter(|cached| {
                inner
                    .me
                    .as_ref()
                    .is_some_and(|me| me.avatar_id.as_deref() == Some(cached.id.as_str()))
            });
        } else {
            remove_quietly(&parts.files.state);
            remove_quietly(&parts.files.avatar);
        }
        let (changes, _) = watch::channel(0);
        let (wakeups, _) = watch::channel(0);
        parts.team_browser.send_replace(has_team_browser(&inner));
        Self {
            http: parts.http,
            device: parts.device,
            sessions: parts.sessions,
            store: parts.store,
            events: parts.events,
            files: parts.files,
            intervals: parts.intervals,
            inner: Mutex::new(inner),
            tokens: Arc::new(tokio::sync::Mutex::new(Tokens {
                stored,
                ..Tokens::default()
            })),
            changes,
            wakeups,
            minimum: parts.minimum,
            team_browser: parts.team_browser,
            is_turnstile_off: AtomicBool::new(false),
            web: super::web::WebSignIns::default(),
            interface_language: parts.interface_language,
        }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Inner> {
        // Plain values; consistent after any panic.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn is_signed_in(&self) -> bool {
        self.lock().signed_in
    }

    pub(super) fn signed_in_user(&self) -> Option<Option<String>> {
        let inner = self.lock();
        inner
            .signed_in
            .then(|| inner.me.as_ref().map(|me| me.id.clone()))
    }

    /// A request needing no sign-in.
    pub(super) async fn public<T: DeserializeOwned>(
        &self,
        call: Call,
        token: Option<&str>,
    ) -> Result<T, ApiError> {
        let answer = self.public_answer(call, token).await?;
        decode(&answer).map_err(|error| errors::api(&error))
    }

    /// A request needing no sign-in whose answer has no body worth reading.
    pub(super) async fn public_answer(
        &self,
        call: Call,
        token: Option<&str>,
    ) -> Result<Answer, ApiError> {
        let result = self.http.send(&call, token).await;
        self.observe(&result);
        result.map_err(|error| errors::api(&error))
    }

    /// A request on behalf of whoever is signed in.
    pub(super) async fn authed<T: DeserializeOwned>(&self, call: Call) -> Result<T, ApiError> {
        let answer = self.authed_answer(call).await?;
        decode(&answer).map_err(|error| errors::api(&error))
    }

    /// A request on behalf of whoever is signed in, renewing the access token when needed.
    pub(super) async fn authed_answer(&self, call: Call) -> Result<Answer, ApiError> {
        self.authed_detailed(call)
            .await
            .map_err(|refusal| refusal.error)
    }

    /// As [`Self::authed_answer`], keeping the server's own error code and parameters for
    /// callers that act on codes clients never see.
    pub(super) async fn authed_detailed(&self, call: Call) -> Result<Answer, super::Refusal> {
        let token = self.access(None).await.map_err(super::Refusal::local)?;
        let mut result = self.http.send(&call, Some(&token)).await;
        if result.as_ref().is_err_and(|error| error.is("unauthorized")) {
            let fresh = self
                .access(Some(&token))
                .await
                .map_err(super::Refusal::local)?;
            result = self.http.send(&call, Some(&fresh)).await;
        }
        self.observe(&result);
        if let Err(error) = &result
            && error.ends_session()
        {
            self.end_session(error).await;
        }
        result.map_err(|error| super::Refusal::from_server(&error))
    }

    /// A download on behalf of whoever is signed in, its body still to be read.
    pub(super) async fn authed_stream(
        &self,
        path: &str,
        from: u64,
    ) -> Result<reqwest::Response, ApiError> {
        let token = self.access(None).await?;
        let mut result = self.http.stream(path, &token, from).await;
        if result.as_ref().is_err_and(|error| error.is("unauthorized")) {
            let fresh = self.access(Some(&token)).await?;
            result = self.http.stream(path, &fresh, from).await;
        }
        self.observe(&result);
        if let Err(error) = &result
            && error.ends_session()
        {
            self.end_session(error).await;
        }
        result.map_err(|error| errors::api(&error))
    }

    /// A valid access token, other than `stale` (one the server just refused).
    pub(super) async fn access(&self, stale: Option<&str>) -> Result<Zeroizing<String>, ApiError> {
        self.renewed_access(stale, Renewal::Kept).await
    }

    /// A valid access token to sign out with, renewed even while renewals can't be saved.
    pub(super) async fn access_to_sign_out(&self) -> Result<Zeroizing<String>, ApiError> {
        self.renewed_access(None, Renewal::Discarded).await
    }

    async fn renewed_access(
        &self,
        stale: Option<&str>,
        renewal: Renewal,
    ) -> Result<Zeroizing<String>, ApiError> {
        let mut tokens = Arc::clone(&self.tokens).lock_owned().await;
        if let Some((token, until)) = &tokens.access
            && Instant::now() < *until
            && stale != Some(token.as_str())
        {
            return Ok(token.clone());
        }
        let stored = tokens.stored.clone().ok_or_else(errors::auth_required)?;
        // Renewing makes the server forget the refresh token held and end the session if it
        // ever comes back, so a renewal that isn't saved is lost at the next start. Renew only
        // while the secret store takes the sign-in (this also saves one it refused before).
        if renewal == Renewal::Kept
            && let Err(error) = self.save_held(&mut tokens).await
        {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not save the sign-in; it is renewed once it can be");
            return Err(not_saved(&error));
        }
        let call = Call::post(
            "/v1/auth/refresh",
            &RefreshRequest {
                refresh_token: stored.refresh_token.clone(),
                device: self.device.clone(),
            },
        )
        .timeout(self.intervals.renewal_limit);
        // The server forgets the refresh token held as it answers, so its answer is kept even
        // when whoever asked stops waiting (a start's time limit, the daemon stopping): the
        // exchange runs on its own and holds the tokens until then.
        let exchange = tokio::spawn(exchange(
            self.http.clone(),
            self.sessions.clone(),
            call,
            stored,
            renewal,
            tokens,
        ));
        let result = exchange.await.unwrap_or_else(|error| {
            Err(ServerError::Malformed(format!(
                "the renewal of the sign-in ended unexpectedly: {error}"
            )))
        });
        self.observe(&result);
        match result {
            Ok(result) => {
                let token = Zeroizing::new(result.access_token.clone());
                self.update_me(result.me);
                Ok(token)
            }
            Err(error) => {
                if error.ends_session() {
                    self.end_session(&error).await;
                }
                Err(errors::api(&error))
            }
        }
    }

    /// A sign-in or registration succeeded: keep its tokens and forget any earlier person.
    pub(super) async fn begin_session(&self, result: AuthResult) -> Result<(), ApiError> {
        let server = self.http.config().url().to_string();
        let stored = StoredSession::new(server, result.refresh_token.clone())
            .map_err(|error| crate::errors::internal("could not start a sign-in", &error))?;
        self.sessions
            .save(&stored)
            .await
            .map_err(crate::errors::api)?;
        let mut tokens = self.tokens.lock().await;
        tokens.access = Some((
            Zeroizing::new(result.access_token.clone()),
            access_deadline(&result),
        ));
        let state_key = stored.state_key();
        tokens.stored = Some(stored);
        tokens.is_unsaved = false;
        drop(tokens);
        let previous_user = {
            let mut inner = self.lock();
            let previous = inner.me.as_ref().map(|me| me.id.clone());
            *inner = Inner {
                signed_in: true,
                state_key,
                ..Inner::default()
            };
            previous
        };
        if previous_user.is_some() {
            remove_quietly(&self.files.avatar);
        }
        self.update_me(result.me);
        Ok(())
    }

    /// The server ended the session (signed out elsewhere, revoked, banned).
    pub(super) async fn end_session(&self, why: &ServerError) {
        tracing::warn!(
            code = why.code().unwrap_or_default(),
            "the account server ended the sign-in"
        );
        self.sign_out_locally().await;
    }

    /// Forgets the sign-in on this computer.
    pub(super) async fn sign_out_locally(&self) {
        *self.tokens.lock().await = Tokens::default();
        if let Err(error) = self.sessions.delete().await {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not remove the stored sign-in");
        }
        remove_quietly(&self.files.state);
        remove_quietly(&self.files.avatar);
        {
            let mut inner = self.lock();
            let published = inner.published.take();
            // Announcements may have been only for who was signed in: the next sync asks anew.
            *inner = Inner {
                published,
                ..Inner::default()
            };
        }
        self.publish();
        self.wake();
    }

    /// Saves the sign-in held; once that works, nothing is left unsaved.
    async fn save_held(&self, tokens: &mut Tokens) -> Result<(), SecretError> {
        if let Some(stored) = &tokens.stored {
            self.sessions.save(stored).await?;
        }
        if std::mem::take(&mut tokens.is_unsaved) {
            tracing::info!("saved the renewed sign-in after all");
        }
        Ok(())
    }

    /// Tries again to save a renewal the secret store refused, unless the sign-in is busy
    /// (renewing saves it first anyway).
    pub(super) async fn retry_saving(&self) {
        let Ok(mut tokens) = self.tokens.try_lock() else {
            return;
        };
        if tokens.is_unsaved {
            // Logged when the renewal was refused; failing again changes nothing.
            let _ = self.save_held(&mut tokens).await;
        }
    }

    /// One last try at saving a refused renewal; whether the secret store now holds the
    /// sign-in the server takes.
    pub(super) async fn save_before_stop(&self) -> bool {
        let mut tokens = self.tokens.lock().await;
        !tokens.is_unsaved || self.save_held(&mut tokens).await.is_ok()
    }

    /// The bearer token for a best-effort request, without renewing it.
    pub(super) async fn current_access(&self) -> Option<Zeroizing<String>> {
        let tokens = self.tokens.lock().await;
        tokens
            .access
            .as_ref()
            .filter(|(_, until)| Instant::now() < *until)
            .map(|(token, _)| token.clone())
    }

    pub(super) fn update_me(&self, me: Me) {
        let mut inner = self.lock();
        if !inner.signed_in {
            return;
        }
        if inner
            .avatar
            .as_ref()
            .is_some_and(|cached| me.avatar_id.as_deref() != Some(cached.id.as_str()))
        {
            inner.avatar = None;
        }
        inner.me = Some(me);
        self.save_locked(&inner);
    }

    /// Notes whether the server answered at all.
    pub(super) fn observe<T>(&self, result: &Result<T, ServerError>) {
        if let Err(ServerError::Answer { code, params, .. }) = result
            && code == "update_required"
            && let Some(minimum) = params.get("minimumVersion")
        {
            let minimum = Some(minimum.clone());
            self.minimum.send_if_modified(|current| {
                let is_changed = *current != minimum;
                *current = minimum;
                is_changed
            });
        }
        let mut inner = self.lock();
        match result {
            Err(error) if error.is_unreachable() => {
                if inner.offline_since.is_none() {
                    inner.offline_since = Some(Timestamp::now());
                    self.save_locked(&inner);
                }
            }
            _ => {
                if inner.offline_since.take().is_some() {
                    self.save_locked(&inner);
                }
            }
        }
    }

    pub(super) fn save_locked(&self, inner: &Inner) {
        let Some(key) = inner.state_key.as_ref().filter(|_| inner.signed_in) else {
            return;
        };
        let state = SavedState {
            server: self.http.config().url().to_string(),
            me: inner.me.clone(),
            offline_since: inner.offline_since,
            outbox: inner.outbox.clone(),
        };
        if let Err(error) = sealed::save(&self.files.state, key, &state) {
            tracing::warn!(%error, "could not save the sign-in state");
        }
    }

    /// Tells clients about the current status if it changed, and the daemon whether the
    /// signed-in person has the team browser.
    pub(super) fn publish(&self) {
        let status = self.status();
        let mut inner = self.lock();
        let team_browser = has_team_browser(&inner);
        self.team_browser
            .send_if_modified(|current| std::mem::replace(current, team_browser) != team_browser);
        if inner.published.as_ref() == Some(&status) {
            return;
        }
        inner.published = Some(status.clone());
        drop(inner);
        self.events.publish(Event::AuthChanged(Box::new(status)));
        self.changes.send_modify(|count| *count += 1);
    }

    /// Asks the background work for a refresh now.
    pub(super) fn wake(&self) {
        self.wakeups.send_modify(|count| *count += 1);
    }
}

/// The team browser goes with the person: nobody signed in, nobody has it.
fn has_team_browser(inner: &Inner) -> bool {
    inner.signed_in && inner.me.as_ref().is_some_and(|me| me.team_browser)
}

/// Sends a renewal and keeps the rotated sign-in it brings before anyone may use the tokens
/// again.
async fn exchange(
    http: Http,
    sessions: SessionStore,
    call: Call,
    stored: StoredSession,
    renewal: Renewal,
    mut tokens: OwnedMutexGuard<Tokens>,
) -> Result<AuthResult, ServerError> {
    let result: Result<AuthResult, ServerError> = http.json(&call, None).await;
    if let Ok(result) = &result {
        let rotated = stored.rotated(result.refresh_token.clone());
        tokens.stored = Some(rotated.clone());
        if renewal == Renewal::Kept {
            // Marked first, in case saving never finishes.
            tokens.is_unsaved = true;
            match sessions.save(&rotated).await {
                Ok(()) => tokens.is_unsaved = false,
                Err(error) => {
                    tracing::error!(error = %crate::errors::Chain(&error), "could not save the renewed sign-in; trying again until the daemon stops");
                }
            }
        }
        let token = Zeroizing::new(result.access_token.clone());
        tokens.access = Some((token, access_deadline(result)));
    }
    result
}

/// When to stop using an access token, measured on the monotonic clock from the server's
/// own idea of how long it lasts.
fn access_deadline(result: &AuthResult) -> Instant {
    let lasts = result
        .access_expires_at
        .duration_since(result.me.server_time);
    let lasts = if lasts.is_negative() {
        Duration::ZERO
    } else {
        lasts.unsigned_abs()
    };
    Instant::now() + lasts.saturating_sub(ACCESS_MARGIN)
}

pub(super) fn remove_quietly(path: &std::path::Path) {
    if let Err(error) = super::files::remove(path) {
        tracing::warn!(path = %path.display(), %error, "could not remove a sign-in file");
    }
}

/// Whether an error means the server couldn't be asked.
pub(super) fn is_unreachable(error: &ApiError) -> bool {
    error.code == ErrorCode::ServerUnreachable
}

/// Whether a request on behalf of whoever is signed in never reached the server: it couldn't
/// be reached, or the sign-in couldn't be renewed because it can't be saved. Both pass, so
/// the request is worth trying again soon.
pub(super) fn is_unasked(error: &ApiError) -> bool {
    matches!(
        error.code,
        ErrorCode::ServerUnreachable | ErrorCode::KeychainFailed | ErrorCode::KeychainDenied
    )
}

/// The sign-in wasn't renewed because the secret store refused to save it.
fn not_saved(error: &SecretError) -> ApiError {
    let code = match error {
        SecretError::Denied(_) => ErrorCode::KeychainDenied,
        _ => ErrorCode::KeychainFailed,
    };
    ApiError::new(
        code,
        "the sign-in can't be saved, so it isn't renewed for now",
    )
}
