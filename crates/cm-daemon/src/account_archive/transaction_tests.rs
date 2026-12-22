use std::fs;
use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ProxyCredentials, ProxyId, ProxyName};
use cm_platform::{MemoryStore, SecretError, SecretStore};
use jiff::Timestamp;
use secrecy::ExposeSecret;

use super::commit;
use super::format::ArchivedProxy;
use super::tests::{extracted_stage, fixture};

pub(super) fn proxy() -> ArchivedProxy {
    ArchivedProxy {
        proxy: Proxy {
            id: ProxyId::generate(),
            name: ProxyName::parse("Route").unwrap(),
            host: Host::parse("proxy.example.test").unwrap(),
            port: NonZeroU16::new(1080).unwrap(),
            has_credentials: true,
            protocol: cm_model::ProxyProtocol::Socks5,
            detail: None,
            front_id: None,
            created_at: Timestamp::now(),
            updated_at: Timestamp::now(),
        },
        credentials: Some(ProxyCredentials {
            username: "account-user".into(),
            password: "private proxy password".into(),
        }),
        core: None,
        hidden: false,
    }
}

#[test]
fn imported_proxy_credentials_are_scoped_to_a_fresh_proxy_and_existing_settings_survive() {
    let (source, mut manifest) = fixture();
    let proxy = proxy();
    let original = proxy.proxy.id;
    manifest.instance.proxy_id = Some(original);
    manifest.proxy = Some(proxy);
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let secrets = MemoryStore::new();
    let stage = extracted_stage(source.path(), &manifest, data.path());
    let applied = commit::apply(&mut store, &secrets, &instances, stage, manifest).unwrap();
    let imported = applied.instance.proxy_id.unwrap();
    assert_ne!(imported, original);
    // The proxy arrives as an ordinary one of the user's, under a fresh id.
    let row = store.proxy(imported).unwrap().unwrap();
    assert_eq!(applied.proxy.as_ref(), Some(&row));
    assert_eq!(row.host.to_string(), "proxy.example.test");
    assert_eq!(row.port.get(), 1080);
    assert_eq!(row.name.as_str(), "Route");
    assert!(row.has_credentials);
    let credentials = secrets.proxy_credentials(imported).unwrap().unwrap();
    assert_eq!(credentials.username, "account-user");
    assert_eq!(
        credentials.password.expose_secret(),
        "private proxy password"
    );
    assert!(secrets.hidden_proxy(imported).unwrap().is_none());
    assert!(secrets.proxy_credentials(original).unwrap().is_none());
    assert!(!store.is_proxy_hidden(imported).unwrap());
    assert!(!store.is_company_managed(applied.instance.id).unwrap());
    assert!(
        store.managed_accounts().unwrap().is_empty(),
        "a file import is not managed"
    );
    assert!(store.load_preferences().unwrap().shortcuts.is_none());
}

#[test]
fn a_delivered_copy_is_managed_and_a_rehidden_proxy_round_trips() {
    let (source, mut manifest) = fixture();
    let mut proxy = proxy();
    proxy.hidden = true;
    manifest.instance.proxy_id = Some(proxy.proxy.id);
    manifest.proxy = Some(proxy);
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let secrets = MemoryStore::new();
    let stage = extracted_stage(source.path(), &manifest, data.path());
    let applied = commit::apply_for(
        &mut store,
        &secrets,
        &instances,
        stage,
        manifest,
        commit::Marks::Delivery("4f1c0d2e-0000-4000-8000-000000000001"),
    )
    .unwrap();
    let id = applied.instance.id;
    // Hidden where it was made, so hidden here too.
    let hidden = applied.instance.proxy_id.unwrap();
    assert!(applied.proxy.is_none());
    assert!(store.is_proxy_hidden(hidden).unwrap());
    assert!(store.list_proxies().unwrap().is_empty());
    let (row, _) = store.any_proxy(hidden).unwrap().unwrap();
    assert_eq!(row.host.to_string(), cm_store::HIDDEN_PROXY_HOST);
    assert!(row.name.as_str().starts_with("managed-"));
    assert!(secrets.proxy_credentials(hidden).unwrap().is_none());
    let managed = store.managed_accounts().unwrap();
    assert_eq!(managed.len(), 1);
    assert_eq!(managed[0].instance, id);
    assert_eq!(
        managed[0].delivery_id,
        "4f1c0d2e-0000-4000-8000-000000000001"
    );
    // Exporting it again carries the real address, marked hidden, inside the copy.
    let collected = super::configuration::collect(&store, &secrets, id).unwrap();
    let archived = collected.proxy.unwrap();
    assert!(archived.hidden);
    assert_eq!(archived.proxy.host.to_string(), "proxy.example.test");
    assert_eq!(archived.credentials.unwrap().username, "account-user");
}

struct UnavailableSecrets;
impl SecretStore for UnavailableSecrets {
    fn proxy_credentials(&self, _: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        Ok(None)
    }
    fn set_proxy_credentials(&self, _: ProxyId, _: &ProxyCredentials) -> Result<(), SecretError> {
        Err(SecretError::Malformed(
            serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
        ))
    }
    fn delete_proxy_credentials(&self, _: ProxyId) -> Result<(), SecretError> {
        Ok(())
    }
    fn hidden_proxy(&self, _: ProxyId) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, SecretError> {
        Ok(None)
    }
    fn set_hidden_proxy(&self, _: ProxyId, _: &[u8]) -> Result<(), SecretError> {
        Err(SecretError::Malformed(
            serde_json::from_str::<serde_json::Value>("{").unwrap_err(),
        ))
    }
    fn delete_hidden_proxy(&self, _: ProxyId) -> Result<(), SecretError> {
        Ok(())
    }
    fn check_access(&self) -> Result<(), SecretError> {
        Ok(())
    }
    fn mcp_secrets(&self, _: &str) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, SecretError> {
        Ok(None)
    }
    fn set_mcp_secrets(&self, _: &str, _: &[u8]) -> Result<(), SecretError> {
        Ok(())
    }
    fn delete_mcp_secrets(&self, _: &str) -> Result<(), SecretError> {
        Ok(())
    }
    fn session_secret(&self) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, SecretError> {
        Ok(None)
    }
    fn set_session_secret(&self, _: &[u8]) -> Result<(), SecretError> {
        Ok(())
    }
    fn delete_session_secret(&self) -> Result<(), SecretError> {
        Ok(())
    }
}

#[test]
fn credential_storage_failure_rolls_back_database_and_never_publishes_data() {
    let (source, mut manifest) = fixture();
    let proxy = proxy();
    manifest.instance.proxy_id = Some(proxy.proxy.id);
    manifest.proxy = Some(proxy);
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let stage = extracted_stage(source.path(), &manifest, data.path());
    assert!(commit::apply(&mut store, &UnavailableSecrets, &instances, stage, manifest).is_err());
    assert!(store.hidden_proxies().unwrap().is_empty());
    assert!(store.list_instances().unwrap().is_empty());
    assert!(store.list_proxies().unwrap().is_empty());
    assert_eq!(fs::read_dir(&instances).unwrap().count(), 0);
    assert_eq!(
        fs::read_dir(data.path().join("account-archive-staging"))
            .unwrap()
            .count(),
        0
    );
}
