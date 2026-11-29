//! Secrets in memory whose pairings item can be made to fail, as a keychain sometimes does.

use std::sync::atomic::{AtomicBool, Ordering};

use cm_model::{ProxyCredentials, ProxyId};
use cm_platform::{MemoryStore, SecretError, SecretStore};
use zeroize::Zeroizing;

#[derive(Default)]
pub(crate) struct FlakyKeychain {
    inner: MemoryStore,
    pub(crate) is_reading_failing: AtomicBool,
    pub(crate) is_writing_failing: AtomicBool,
}

impl FlakyKeychain {
    pub(crate) fn fail_reads(&self, failing: bool) {
        self.is_reading_failing.store(failing, Ordering::SeqCst);
    }

    pub(crate) fn fail_writes(&self, failing: bool) {
        self.is_writing_failing.store(failing, Ordering::SeqCst);
    }
}

impl SecretStore for FlakyKeychain {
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

    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.session_secret()
    }

    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        self.inner.set_session_secret(value)
    }

    fn delete_session_secret(&self) -> Result<(), SecretError> {
        self.inner.delete_session_secret()
    }

    fn pairings(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        if self.is_reading_failing.load(Ordering::SeqCst) {
            return Err(SecretError::Damaged);
        }
        self.inner.pairings()
    }

    fn set_pairings(&self, value: &[u8]) -> Result<(), SecretError> {
        if self.is_writing_failing.load(Ordering::SeqCst) {
            return Err(SecretError::Damaged);
        }
        self.inner.set_pairings(value)
    }

    fn delete_pairings(&self) -> Result<(), SecretError> {
        self.inner.delete_pairings()
    }
}
