//! The sign-in kept in the system's secret store (the macOS keychain, Windows Credential
//! Manager): the refresh token, the server it belongs to, and the key that seals the local
//! state file. The access token only ever lives in memory.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_platform::{SecretError, SecretStore};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

const VERSION: u32 = 1;

/// What the secret store keeps; wiped from memory when dropped.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StoredSession {
    v: u32,
    /// The server's origin: a token is never sent anywhere else.
    pub(crate) server: String,
    pub(crate) refresh_token: String,
    /// Base64 of 32 random bytes.
    state_key: String,
}

impl Drop for StoredSession {
    fn drop(&mut self) {
        self.refresh_token.zeroize();
        self.state_key.zeroize();
    }
}

impl std::fmt::Debug for StoredSession {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("StoredSession")
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

impl StoredSession {
    /// A new sign-in with a fresh state key.
    pub(crate) fn new(server: String, refresh_token: String) -> std::io::Result<Self> {
        let mut key = Zeroizing::new([0_u8; 32]);
        getrandom::fill(key.as_mut()).map_err(std::io::Error::other)?;
        Ok(Self {
            v: VERSION,
            server,
            refresh_token,
            state_key: STANDARD.encode(key.as_ref()),
        })
    }

    /// The same sign-in with a rotated refresh token.
    pub(crate) fn rotated(&self, refresh_token: String) -> Self {
        Self {
            v: VERSION,
            server: self.server.clone(),
            refresh_token,
            state_key: self.state_key.clone(),
        }
    }

    /// The same sign-in, kept for the server's current address instead of a former one.
    pub(crate) fn moved_to(&self, server: String) -> Self {
        Self {
            v: VERSION,
            server,
            refresh_token: self.refresh_token.clone(),
            state_key: self.state_key.clone(),
        }
    }

    pub(crate) fn state_key(&self) -> Option<Zeroizing<Vec<u8>>> {
        STANDARD
            .decode(&self.state_key)
            .ok()
            .filter(|key| key.len() == 32)
            .map(Zeroizing::new)
    }
}

/// Talks to the secret store off the async threads: the keychain may wait for a prompt.
#[derive(Clone)]
pub(crate) struct SessionStore {
    secrets: Arc<dyn SecretStore>,
}

impl SessionStore {
    pub(crate) fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self { secrets }
    }

    /// The stored sign-in; an unreadable one counts as none.
    pub(crate) async fn load(&self) -> Result<Option<StoredSession>, SecretError> {
        let secrets = Arc::clone(&self.secrets);
        let bytes = blocking(move || secrets.session_secret()).await?;
        let Some(bytes) = bytes else {
            return Ok(None);
        };
        match serde_json::from_slice::<StoredSession>(&bytes) {
            Ok(session) if session.v == VERSION && session.state_key().is_some() => {
                Ok(Some(session))
            }
            _ => {
                tracing::warn!("the stored sign-in is unreadable; signing out");
                Ok(None)
            }
        }
    }

    pub(crate) async fn save(&self, session: &StoredSession) -> Result<(), SecretError> {
        let bytes = Zeroizing::new(serde_json::to_vec(session).map_err(SecretError::Malformed)?);
        let secrets = Arc::clone(&self.secrets);
        blocking(move || secrets.set_session_secret(&bytes)).await
    }

    pub(crate) async fn delete(&self) -> Result<(), SecretError> {
        let secrets = Arc::clone(&self.secrets);
        blocking(move || secrets.delete_session_secret()).await
    }
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, SecretError> + Send + 'static,
) -> Result<T, SecretError> {
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result,
        Err(error) => std::panic::resume_unwind(error.into_panic()),
    }
}

#[cfg(test)]
mod tests {
    use cm_platform::MemoryStore;

    use super::*;

    #[tokio::test]
    async fn keeps_rotates_and_forgets_the_sign_in() {
        let store = SessionStore::new(Arc::new(MemoryStore::new()));
        assert!(store.load().await.unwrap().is_none());
        let session = StoredSession::new("https://cm.example.com/".into(), "r1".into()).unwrap();
        store.save(&session).await.unwrap();
        let loaded = store.load().await.unwrap().unwrap();
        assert_eq!(loaded.refresh_token, "r1");
        let rotated = loaded.rotated("r2".into());
        assert_eq!(rotated.state_key(), session.state_key());
        store.save(&rotated).await.unwrap();
        assert_eq!(store.load().await.unwrap().unwrap().refresh_token, "r2");
        assert!(!format!("{rotated:?}").contains("r2"));
        store.delete().await.unwrap();
        assert!(store.load().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn an_unreadable_sign_in_counts_as_none() {
        let secrets = Arc::new(MemoryStore::new());
        secrets.set_session_secret(b"{not json").unwrap();
        let store = SessionStore::new(secrets);
        assert!(store.load().await.unwrap().is_none());
    }
}
