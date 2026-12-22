//! A secret store that a test can make fail, as a keychain does.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_model::{ProxyCredentials, ProxyId};
use cm_platform::{SecretError, SecretStore};
use zeroize::Zeroizing;

/// What fails while it is set.
#[derive(Clone, Default)]
pub struct Faults {
    /// Reading a SOCKS5 proxy's credentials.
    pub credentials_unreadable: Arc<AtomicBool>,
    /// Removing a proxy's Xray node.
    pub nodes_stuck: Arc<AtomicBool>,
    /// Storing one waits instead, as for an answer to a prompt.
    pub nodes_held: Arc<AtomicBool>,
}

impl Faults {
    pub fn wrap(self, inner: Arc<dyn SecretStore>) -> Arc<dyn SecretStore> {
        Arc::new(FlakySecrets {
            inner,
            faults: self,
        })
    }
}

struct FlakySecrets {
    inner: Arc<dyn SecretStore>,
    faults: Faults,
}

fn fail_if(flag: &AtomicBool) -> Result<(), SecretError> {
    if flag.load(Ordering::SeqCst) {
        let unreadable = serde_json::from_str::<()>("").unwrap_err();
        return Err(SecretError::Malformed(unreadable));
    }
    Ok(())
}

impl SecretStore for FlakySecrets {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        fail_if(&self.faults.credentials_unreadable)?;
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

    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.proxy_core(proxy)
    }

    fn set_proxy_core(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        while self.faults.nodes_held.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.inner.set_proxy_core(proxy, value)
    }

    fn delete_proxy_core(&self, proxy: ProxyId) -> Result<(), SecretError> {
        fail_if(&self.faults.nodes_stuck)?;
        self.inner.delete_proxy_core(proxy)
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
}
