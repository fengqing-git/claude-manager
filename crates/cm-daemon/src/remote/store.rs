//! Reading and writing what phone remote control keeps: the pairings in the keychain (on a
//! blocking thread, since the keychain may take a while) and the phones' rows, the audit log and
//! the phones waiting to be removed from the member in the database.

use std::sync::Arc;

use cm_platform::{SecretError, SecretStore};
use cm_proto::ApiError;
use cm_store::{RemoteAuditRecord, RemotePhoneRecord, RemoteRemovalRecord};
use jiff::Timestamp;

use super::secrets::{Pairings, PairingsError, PhoneId};
use crate::errors::Chain;
use crate::store_handle::StoreHandle;

#[derive(Debug, thiserror::Error)]
pub(crate) enum KeychainError {
    #[error("the keychain refused")]
    Secret(#[from] SecretError),
    #[error("the pairings in the keychain can't be used")]
    Pairings(#[from] PairingsError),
    #[error("a keychain task failed")]
    Task(#[from] tokio::task::JoinError),
}

impl KeychainError {
    /// `keychain_denied` or `keychain_failed`, logged here.
    pub(crate) fn to_api(&self) -> ApiError {
        let is_denied = matches!(self, Self::Secret(SecretError::Denied(..)));
        tracing::warn!(error = %Chain(self), "the phone pairings could not be kept");
        let error = if is_denied {
            ApiError::new(
                cm_proto::ErrorCode::KeychainDenied,
                "keychain access denied",
            )
        } else {
            ApiError::new(
                cm_proto::ErrorCode::KeychainFailed,
                "the keychain could not keep the phone pairings",
            )
        };
        // The catalog's own words are about proxy passwords.
        error.with_param("reason", "phone_pairings")
    }
}

#[derive(Clone)]
pub(crate) struct Keep {
    secrets: Arc<dyn SecretStore>,
    store: StoreHandle,
}

impl Keep {
    pub(crate) fn new(secrets: Arc<dyn SecretStore>, store: StoreHandle) -> Self {
        Self { secrets, store }
    }

    pub(crate) async fn load_pairings(&self) -> Result<Option<Pairings>, KeychainError> {
        let secrets = Arc::clone(&self.secrets);
        let bytes = tokio::task::spawn_blocking(move || secrets.pairings()).await??;
        match bytes {
            Some(bytes) => Ok(Some(Pairings::decode(&bytes)?)),
            None => Ok(None),
        }
    }

    /// All or nothing: on failure the keychain still holds what it held.
    pub(crate) async fn save_pairings(&self, pairings: &Pairings) -> Result<(), KeychainError> {
        let bytes = pairings.encode()?;
        let secrets = Arc::clone(&self.secrets);
        tokio::task::spawn_blocking(move || secrets.set_pairings(&bytes)).await??;
        Ok(())
    }

    pub(crate) async fn delete_pairings(&self) -> Result<(), KeychainError> {
        let secrets = Arc::clone(&self.secrets);
        tokio::task::spawn_blocking(move || secrets.delete_pairings()).await??;
        Ok(())
    }

    pub(crate) async fn phones(&self) -> Result<Vec<RemotePhoneRecord>, ApiError> {
        self.store.call(|store| store.remote_phones()).await
    }

    pub(crate) async fn save_phone(&self, record: RemotePhoneRecord) -> Result<(), ApiError> {
        self.store
            .call(move |store| store.save_remote_phone(&record))
            .await
    }

    pub(crate) async fn delete_phone(&self, phone: PhoneId) -> Result<(), ApiError> {
        self.store
            .call(move |store| store.delete_remote_phone(&phone.to_string()).map(drop))
            .await
    }

    /// Deletes every row whose phone is not in `keep`; returns how many went.
    pub(crate) async fn retain_phones(&self, keep: Vec<PhoneId>) -> Result<usize, ApiError> {
        let keep: Vec<String> = keep.iter().map(ToString::to_string).collect();
        self.store
            .call(move |store| store.retain_remote_phones(&keep))
            .await
            .map(|deleted| deleted.len())
    }

    pub(crate) async fn set_last_seen(&self, seen: Vec<(PhoneId, Timestamp)>) {
        if seen.is_empty() {
            return;
        }
        let seen: Vec<(String, Timestamp)> = seen
            .into_iter()
            .map(|(phone, at)| (phone.to_string(), at))
            .collect();
        if let Err(error) = self
            .store
            .call(move |store| store.set_remote_last_seen(&seen))
            .await
        {
            tracing::warn!(code = %error.code, "could not record when phones were last seen");
        }
    }

    /// Best effort: an entry that can't be written is logged and dropped.
    pub(crate) async fn audit(&self, record: RemoteAuditRecord) {
        if let Err(error) = self
            .store
            .call(move |store| store.add_remote_audit(&record))
            .await
        {
            tracing::warn!(code = %error.code, "could not write the phone audit log");
        }
    }

    /// The phones waiting to be removed from the member, oldest first.
    pub(crate) async fn removals(&self) -> Result<Vec<RemoteRemovalRecord>, ApiError> {
        self.store.call(|store| store.remote_removals()).await
    }

    /// Whether it now waits; not when it did already or too many do.
    pub(crate) async fn add_removal(&self, record: RemoteRemovalRecord) -> Result<bool, ApiError> {
        self.store
            .call(move |store| store.add_remote_removal(&record))
            .await
    }

    pub(crate) async fn set_removal_attempts(&self, device: String, attempts: u32) {
        if let Err(error) = self
            .store
            .call(move |store| store.set_remote_removal_attempts(&device, attempts))
            .await
        {
            tracing::warn!(code = %error.code, "could not record a phone removal's tries");
        }
    }

    pub(crate) async fn delete_removal(&self, device: String) {
        if let Err(error) = self
            .store
            .call(move |store| store.delete_remote_removal(&device).map(drop))
            .await
        {
            tracing::warn!(code = %error.code, "could not drop a finished phone removal");
        }
    }

    /// Drops the removals not for `user`, or all of them without one.
    pub(crate) async fn retain_removals(&self, user: Option<String>) {
        if let Err(error) = self
            .store
            .call(move |store| store.retain_remote_removals(user.as_deref()).map(drop))
            .await
        {
            tracing::warn!(code = %error.code, "could not drop another member's phone removals");
        }
    }

    pub(crate) async fn activity(
        &self,
        phone: PhoneId,
        actions: &'static [&'static str],
        limit: usize,
    ) -> Result<Vec<RemoteAuditRecord>, ApiError> {
        self.store
            .call(move |store| store.remote_activity(&phone.to_string(), actions, limit))
            .await
    }
}
