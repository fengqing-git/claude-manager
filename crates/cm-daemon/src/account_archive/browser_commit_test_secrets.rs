use cm_model::{BrowserKeyId, ProxyCredentials, ProxyId};
use cm_platform::{BrowserEncryptionKey, MemoryStore, SecretError, SecretStore};
use zeroize::Zeroizing;

pub(super) struct Secrets {
    inner: MemoryStore,
    fail_on_key: bool,
    competing: bool,
    conditional_only: bool,
    attempted: std::sync::Mutex<Vec<BrowserKeyId>>,
}

impl Secrets {
    pub fn new(fail_on_key: bool) -> Self {
        Self {
            inner: MemoryStore::new(),
            fail_on_key,
            competing: false,
            conditional_only: false,
            attempted: std::sync::Mutex::new(Vec::new()),
        }
    }

    pub fn competing() -> Self {
        Self {
            competing: true,
            ..Self::new(false)
        }
    }

    /// A store where a separate read and delete would be visible as a test failure.
    pub fn conditional_only() -> Self {
        Self {
            conditional_only: true,
            ..Self::new(false)
        }
    }

    pub fn attempted_ids(&self) -> Vec<BrowserKeyId> {
        self.attempted.lock().expect("test lock").clone()
    }
}

impl SecretStore for Secrets {
    fn browser_key(&self, id: BrowserKeyId) -> Result<Option<BrowserEncryptionKey>, SecretError> {
        self.inner.browser_key(id)
    }

    fn insert_browser_key(
        &self,
        id: BrowserKeyId,
        key: &BrowserEncryptionKey,
    ) -> Result<(), SecretError> {
        self.attempted.lock().expect("test lock").push(id);
        if self.competing {
            self.inner.insert_browser_key(id, key)?;
            return Err(SecretError::BrowserKeyExists);
        }
        if self.fail_on_key {
            Err(SecretError::BrowserKeysUnsupported)
        } else {
            self.inner.insert_browser_key(id, key)
        }
    }

    fn delete_browser_key(&self, id: BrowserKeyId) -> Result<(), SecretError> {
        assert!(
            !self.conditional_only,
            "ownership check was a separate step"
        );
        self.inner.delete_browser_key(id)
    }

    fn delete_browser_key_if(
        &self,
        id: BrowserKeyId,
        owned: &dyn Fn(&BrowserEncryptionKey) -> bool,
    ) -> Result<bool, SecretError> {
        self.inner.delete_browser_key_if(id, owned)
    }

    fn proxy_credentials(&self, id: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.inner.proxy_credentials(id)
    }

    fn set_proxy_credentials(&self, _: ProxyId, _: &ProxyCredentials) -> Result<(), SecretError> {
        Err(SecretError::BrowserKeysUnsupported)
    }

    fn delete_proxy_credentials(&self, id: ProxyId) -> Result<(), SecretError> {
        self.inner.delete_proxy_credentials(id)
    }

    fn hidden_proxy(&self, id: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.inner.hidden_proxy(id)
    }

    fn set_hidden_proxy(&self, _: ProxyId, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::BrowserKeysUnsupported)
    }

    fn delete_hidden_proxy(&self, id: ProxyId) -> Result<(), SecretError> {
        self.inner.delete_hidden_proxy(id)
    }

    fn check_access(&self) -> Result<(), SecretError> {
        Ok(())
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
