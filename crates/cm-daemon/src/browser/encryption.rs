use cm_model::BrowserKeyId;
use cm_platform::BrowserEncryptionKey;
use cm_proto::{ApiError, ErrorCode};
use std::sync::{Arc, Weak};

use crate::errors::IntoApiError;

#[cfg(any(target_os = "macos", windows))]
#[path = "encryption_cleanup.rs"]
mod cleanup;

impl super::Browsers {
    #[cfg(any(target_os = "macos", windows))]
    pub(crate) fn retry_encryption_cleanup(&self) {
        let Some(daemon) = self.daemon.get().and_then(Weak::upgrade) else {
            return;
        };
        cleanup::schedule(daemon.store.clone(), Arc::clone(&daemon.secrets));
    }

    pub(super) async fn encryption_key(
        &self,
        version: u32,
        key_id: Option<BrowserKeyId>,
    ) -> Result<Option<BrowserEncryptionKey>, ApiError> {
        if version == 0 && key_id.is_none() {
            return Ok(None);
        }
        if version != cm_store::BROWSER_ENCRYPTION_VERSION {
            return Err(ApiError::invalid_request(
                "unsupported browser encryption version",
            ));
        }
        let key_id = key_id.ok_or_else(|| {
            ApiError::new(
                ErrorCode::KeychainFailed,
                "account browser key reference is missing",
            )
        })?;
        let daemon = self.daemon.get().and_then(Weak::upgrade).ok_or_else(|| {
            ApiError::new(
                ErrorCode::KeychainFailed,
                "account browser key is unavailable",
            )
        })?;
        let secrets = Arc::clone(&daemon.secrets);
        let load = tokio::task::spawn_blocking(move || secrets.browser_key(key_id));
        let key = tokio::select! {
            () = daemon.shutdown.cancelled() => return Err(ApiError::disconnected()),
            result = load => result.map_err(crate::errors::api)?.map_err(IntoApiError::into_api)?,
        };
        key.map(Some).ok_or_else(|| {
            ApiError::new(ErrorCode::KeychainFailed, "account browser key is missing")
        })
    }
}
