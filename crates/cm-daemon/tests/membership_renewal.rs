//! Renewing the Claude Manager sign-in while the secret store refuses to save it (a full
//! disk). The server rotates the refresh token on every renewal and ends the session when an
//! old one comes back, so a renewal that isn't saved must never meet a restart.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_client::Client;
use cm_daemon::Intervals;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_model::{BrowserKeyId, ProxyCredentials, ProxyId};
use cm_platform::{BrowserEncryptionKey, MemoryStore, SecretError, SecretStore};
use cm_proto::{AuthState, ErrorCode, UpdateProfile, method};
use common::membership::{self, EMAIL};
use common::{TestDaemon, eventually, fast_timing};
use jiff::SignedDuration;
use tempfile::TempDir;
use zeroize::Zeroizing;

/// How many more times the sign-in may be saved; `None` for any number.
#[derive(Clone, Default)]
struct Saves {
    left: Arc<Mutex<Option<usize>>>,
    refused: Arc<Mutex<usize>>,
}

impl Saves {
    fn allow(&self, count: usize) {
        *self.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(count);
    }

    fn allow_all(&self) {
        *self.left.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn refused(&self) -> usize {
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn take(&self) -> bool {
        let mut left = self.left.lock().unwrap_or_else(PoisonError::into_inner);
        match left.as_mut() {
            None => true,
            Some(0) => {
                *self.refused.lock().unwrap_or_else(PoisonError::into_inner) += 1;
                false
            }
            Some(count) => {
                *count -= 1;
                true
            }
        }
    }
}

/// The daemon's secret store, refusing to save the sign-in once `saves` run out.
struct FullDisk {
    inner: Arc<dyn SecretStore>,
    saves: Saves,
}

impl SecretStore for FullDisk {
    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        if !self.saves.take() {
            let refused = serde_json::from_str::<()>("").unwrap_err();
            return Err(SecretError::Malformed(refused));
        }
        self.inner.set_session_secret(value)
    }

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.session_secret()
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        self.inner.delete_session_secret()
    }

    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.inner.proxy_credentials(proxy)
    }

    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        self.inner.set_proxy_credentials(proxy, credentials)
    }

    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        self.inner.delete_proxy_credentials(proxy)
    }

    fn check_access(&self) -> Result<(), SecretError> {
        self.inner.check_access()
    }

    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.mcp_secrets(server)
    }

    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        self.inner.set_mcp_secrets(server, value)
    }

    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        self.inner.delete_mcp_secrets(server)
    }

    fn browser_key(&self, id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
        self.inner.browser_key(id)
    }

    fn insert_browser_key(
        &self,
        id: BrowserKeyId,
        key: &BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        self.inner.insert_browser_key(id, key)
    }

    fn delete_browser_key(&self, id: BrowserKeyId) -> Result<(), SecretError> {
        self.inner.delete_browser_key(id)
    }

    fn delete_browser_key_if(
        &self,
        id: BrowserKeyId,
        owned: &dyn Fn(&BrowserEncryptionKey) -> bool,
    ) -> Result<bool, SecretError> {
        self.inner.delete_browser_key_if(id, owned)
    }
}

struct Setup {
    server: FakeAccountServer,
    secrets: Arc<MemoryStore>,
    daemon: TestDaemon,
    client: Client,
    /// What the secret store held right after signing in.
    signed_in: Vec<u8>,
}

/// Signed in to a server whose access tokens are always due for renewal, with the sign-in
/// saved at most `saves` times from the start (the sign-in itself is one).
async fn signed_in(saves: &Saves, allowed: usize, intervals: Intervals) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_access_ttl(SignedDuration::from_secs(1));
    let secrets = Arc::new(MemoryStore::new());
    saves.allow(allowed);
    let wrapped = saves.clone();
    let daemon = membership::daemon_with_wrapped_secrets(
        TempDir::new().unwrap(),
        Arc::clone(&secrets),
        move |inner| {
            Arc::new(FullDisk {
                inner,
                saves: wrapped,
            })
        },
        &server,
        intervals,
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    membership::sign_in(&client, &server, EMAIL).await;
    let signed_in = held(&secrets);
    Setup {
        server,
        secrets,
        daemon,
        client,
        signed_in,
    }
}

fn held(secrets: &MemoryStore) -> Vec<u8> {
    secrets.session_secret().unwrap().unwrap().to_vec()
}

fn count(server: &FakeAccountServer, path: &str) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path == path)
        .count()
}

/// Stops the daemon, starts another on the same data and secret store (saving works there),
/// and checks that the server still takes the sign-in it finds.
async fn still_signed_in_after_a_restart(setup: Setup) {
    let Setup {
        server,
        secrets,
        daemon,
        client,
        ..
    } = setup;
    drop(client);
    let dir = daemon.stop().await;
    let daemon = membership::daemon_with_secrets(dir, secrets, &server, fast_timing()).await;
    let client = daemon.client().await;
    let answer = ask_the_server(&client).await;
    assert!(answer.is_ok(), "the server refused the sign-in: {answer:?}");
    let status = client.call::<method::AuthStatusGet>(()).await.unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    daemon.stop().await;
}

/// A request the server answers only for whoever is signed in.
async fn ask_the_server(client: &Client) -> Result<cm_proto::AuthStatus, cm_proto::ApiError> {
    client
        .call::<method::ProfileUpdate>(UpdateProfile {
            username: "Zoe".into(),
        })
        .await
}

/// Syncing hardly ever, so nothing renews or saves the sign-in on its own except the retry
/// on every `tick`.
fn rarely_syncing(tick: Duration) -> Intervals {
    let hour = Duration::from_secs(3600);
    Intervals {
        refresh: hour,
        retry: hour,
        tick,
        ..membership::quick()
    }
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_saved_is_not_renewed() {
    let saves = Saves::default();
    let setup = signed_in(&saves, 1, membership::quick()).await;
    assert_eq!(
        count(&setup.server, "/v1/auth/refresh"),
        0,
        "renewed unsaved"
    );
    let refused = ask_the_server(&setup.client).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::KeychainFailed);
    assert_eq!(
        count(&setup.server, "/v1/auth/refresh"),
        0,
        "renewed unsaved"
    );
    let status = setup
        .client
        .call::<method::AuthStatusGet>(())
        .await
        .unwrap();
    assert_eq!(
        status.state,
        AuthState::SignedIn,
        "still signed in: {status:?}"
    );
    assert_eq!(held(&setup.secrets), setup.signed_in);
    still_signed_in_after_a_restart(setup).await;
}

#[tokio::test]
async fn a_renewal_the_store_refused_is_saved_once_it_can_be() {
    let saves = Saves::default();
    // The sign-in, then the check before the first renewal; the renewal itself is refused.
    let setup = signed_in(&saves, 2, rarely_syncing(Duration::from_millis(50))).await;
    assert_eq!(count(&setup.server, "/v1/auth/refresh"), 1);
    assert!(saves.refused() >= 1);
    assert_eq!(
        held(&setup.secrets),
        setup.signed_in,
        "nothing new was saved"
    );
    saves.allow_all();
    eventually(|| async { held(&setup.secrets) != setup.signed_in }).await;
    still_signed_in_after_a_restart(setup).await;
}

#[tokio::test]
async fn a_renewal_the_store_refused_is_saved_when_the_daemon_stops() {
    let saves = Saves::default();
    // No retries while the daemon runs: only stopping can save it.
    let setup = signed_in(&saves, 2, rarely_syncing(Duration::from_secs(3600))).await;
    assert_eq!(count(&setup.server, "/v1/auth/refresh"), 1);
    assert!(saves.refused() >= 1);
    saves.allow_all();
    assert_eq!(
        held(&setup.secrets),
        setup.signed_in,
        "nothing new was saved"
    );
    still_signed_in_after_a_restart(setup).await;
}

#[tokio::test]
async fn signing_out_while_the_sign_in_cannot_be_saved_still_tells_the_server() {
    let saves = Saves::default();
    let setup = signed_in(&saves, 1, membership::quick()).await;
    let status = setup.client.call::<method::AuthLogout>(()).await.unwrap();
    assert_eq!(status.state, AuthState::SignedOut);
    assert_eq!(count(&setup.server, "/v1/auth/logout"), 1);
    assert!(setup.secrets.session_secret().unwrap().is_none());
    setup.daemon.stop().await;
}
