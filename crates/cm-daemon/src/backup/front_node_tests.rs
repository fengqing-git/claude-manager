//! Restoring SOCKS5 servers with and without a front node: whatever was stored before, the
//! record and the stored node agree afterwards or the proxy is refused, never dialed past its
//! front node.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use cm_platform::MemoryStore;
use cm_proto::ErrorCode;
use cm_proxy_link::CoreSpec;
use serde_json::json;

use super::*;
use crate::backup::fixtures::{self, decode_value, fronted_socks, json_of};
use crate::proxy_upstream::saved_core;

/// The usual settings with nothing but their proxy, `tokyo`, under this id.
fn only_the_proxy(id: ProxyId) -> Settings {
    let mut settings = fixtures::settings();
    settings.instances.clear();
    settings.folders.clear();
    settings.proxies[0].id = id;
    settings
}

/// A backup from when the proxy was dialed directly.
fn plain(id: ProxyId) -> Payload {
    let credentials = ProxyCredentials {
        username: "user".to_owned(),
        password: "proxy-secret-7319".into(),
    };
    Payload::new(
        only_the_proxy(id),
        BTreeMap::from([(id, credentials)]),
        BTreeMap::new(),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap()
}

/// A backup from when the proxy ran `node`.
fn fronted(id: ProxyId, node: &CoreSpec) -> Payload {
    let mut settings = only_the_proxy(id);
    settings.proxies[0] = Proxy {
        id,
        ..fixtures::proxy_of("tokyo", node)
    };
    Payload::new(
        settings,
        BTreeMap::new(),
        BTreeMap::from([(id, node.clone())]),
        Timestamp::UNIX_EPOCH,
    )
    .unwrap()
}

/// The same backup made by an App from before front nodes, which leaves out the node.
fn without_node(backup: &Payload) -> Payload {
    let mut json = json_of(backup);
    json["version"] = json!(1);
    json["proxies"][0].as_object_mut().unwrap().remove("core");
    decode_value(&json).unwrap()
}

pub(super) fn restore(
    store: &mut Store,
    secrets: &dyn SecretStore,
    backup: &Payload,
) -> Result<Applied, ApiError> {
    let backup = decode_value(&json_of(backup)).unwrap();
    let now = Timestamp::UNIX_EPOCH;
    apply(store, secrets, &backup, &HashMap::new(), now).unwrap()
}

/// The proxy's record, and the node it runs if it runs one.
fn stored(
    store: &Store,
    secrets: &dyn SecretStore,
    id: ProxyId,
) -> (Proxy, Result<Option<CoreSpec>, ApiError>) {
    let proxy = store.proxy(id).unwrap().unwrap();
    let node = saved_core(secrets, &proxy);
    (proxy, node)
}

fn assert_fronted(store: &Store, secrets: &dyn SecretStore, id: ProxyId, case: &str) {
    let (proxy, node) = stored(store, secrets, id);
    assert!(
        proxy.protocol.is_native() && !proxy.has_credentials,
        "{case}"
    );
    assert_eq!(proxy.detail.as_deref(), Some("chained"), "{case}");
    assert_eq!(proxy.host.to_string(), "203.0.113.9", "{case}");
    assert_eq!(node.unwrap(), Some(fronted_socks()), "{case}");
}

#[test]
fn a_front_node_comes_back_with_its_proxy_whatever_was_there() {
    let id = ProxyId::generate();
    for (case, before) in [
        ("a fresh computer", None),
        ("over a plain proxy", Some(plain(id))),
    ] {
        let mut store = Store::open_in_memory().unwrap();
        let secrets = MemoryStore::new();
        if let Some(backup) = &before {
            restore(&mut store, &secrets, backup).unwrap();
            assert!(stored(&store, &secrets, id).1.unwrap().is_none(), "{case}");
        }
        let applied = restore(&mut store, &secrets, &fronted(id, &fronted_socks())).unwrap();
        assert_fronted(&store, &secrets, id, case);
        assert_eq!(
            applied.stale_credentials.contains(&id),
            before.is_some(),
            "{case}"
        );
    }

    // The node says itself that it has a front node, even when the record no longer does.
    let mut backup = fronted(id, &fronted_socks());
    backup.proxies[0].detail = None;
    let mut store = Store::open_in_memory().unwrap();
    let secrets = MemoryStore::new();
    restore(&mut store, &secrets, &backup).unwrap();
    assert_fronted(&store, &secrets, id, "a lost description");
}

#[test]
fn a_plain_proxy_restored_over_one_with_a_front_node_is_dialed_directly_again() {
    let id = ProxyId::generate();
    let mut store = Store::open_in_memory().unwrap();
    let secrets = MemoryStore::new();
    restore(&mut store, &secrets, &fronted(id, &fronted_socks())).unwrap();
    restore(&mut store, &secrets, &plain(id)).unwrap();
    let (proxy, node) = stored(&store, &secrets, id);
    assert!(proxy.detail.is_none() && proxy.has_credentials);
    assert!(node.unwrap().is_none());
    assert!(secrets.proxy_core(id).unwrap().is_none());
    let credentials = secrets.proxy_credentials(id).unwrap().unwrap();
    assert_eq!(credentials.username, "user");
}

/// From now on, a change of a proxy leaves a reference to nothing, which the database at `path`
/// only notices when it commits.
pub(super) fn refuse_commits(path: &std::path::Path) {
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch(
            "CREATE TABLE dangling (
               proxy TEXT REFERENCES proxies (id) DEFERRABLE INITIALLY DEFERRED
             );
             CREATE TRIGGER dangle AFTER UPDATE ON proxies
             BEGIN INSERT INTO dangling VALUES ('nobody'); END;",
        )
        .unwrap();
}

#[test]
fn a_restore_that_cannot_be_committed_puts_the_node_back() {
    let id = ProxyId::generate();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("state.db");
    let mut store = Store::open(&path).unwrap();
    let secrets = MemoryStore::new();
    restore(&mut store, &secrets, &fronted(id, &fronted_socks())).unwrap();
    refuse_commits(&path);

    let now = Timestamp::UNIX_EPOCH;
    let refused = apply(&mut store, &secrets, &plain(id), &HashMap::new(), now).err();
    let reason = Chain(&refused.unwrap()).to_string();
    assert!(reason.contains("FOREIGN KEY"), "{reason}");
    assert_fronted(&store, &secrets, id, "nothing changed");
    assert!(secrets.proxy_credentials(id).unwrap().is_none());
}

#[test]
fn a_node_that_cannot_be_removed_fails_the_restore() {
    let id = ProxyId::generate();
    let mut store = Store::open_in_memory().unwrap();
    let secrets = StickyNodes::default();
    restore(&mut store, &secrets, &fronted(id, &fronted_socks())).unwrap();
    let refused = restore(&mut store, &secrets, &plain(id)).err().unwrap();
    assert_eq!(refused.code, ErrorCode::KeychainFailed);
    assert_fronted(&store, &secrets, id, "nothing changed");
    assert!(secrets.proxy_credentials(id).unwrap().is_none());
}

#[test]
fn a_backup_that_lacks_the_front_node_never_leads_past_it() {
    let id = ProxyId::generate();
    let complete = fronted(id, &fronted_socks());
    for (case, before) in [
        ("a fresh computer", None),
        ("over a plain proxy", Some(plain(id))),
        ("over itself", Some(fronted(id, &fronted_socks()))),
    ] {
        let mut store = Store::open_in_memory().unwrap();
        let secrets = MemoryStore::new();
        if let Some(backup) = &before {
            restore(&mut store, &secrets, backup).unwrap();
        }
        restore(&mut store, &secrets, &without_node(&complete)).unwrap();
        let (proxy, node) = stored(&store, &secrets, id);
        assert_eq!(proxy.detail.as_deref(), Some("chained"), "{case}");
        let error = node.unwrap_err();
        assert_eq!(error.param("reason"), Some("front_unclear"), "{case}");
        assert_eq!(error.param("proxy"), Some("tokyo"), "{case}");
        assert!(secrets.proxy_core(id).unwrap().is_none(), "{case}");
    }
}

/// Memory secrets whose nodes can be stored but not removed.
#[derive(Default)]
pub(super) struct StickyNodes(MemoryStore);

impl SecretStore for StickyNodes {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.0.proxy_credentials(proxy)
    }
    fn set_proxy_credentials(
        &self,
        proxy: ProxyId,
        credentials: &ProxyCredentials,
    ) -> Result<(), SecretError> {
        self.0.set_proxy_credentials(proxy, credentials)
    }
    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        self.0.delete_proxy_credentials(proxy)
    }
    fn proxy_core(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.proxy_core(proxy)
    }
    fn set_proxy_core(&self, proxy: ProxyId, value: &[u8]) -> Result<(), SecretError> {
        self.0.set_proxy_core(proxy, value)
    }
    fn delete_proxy_core(&self, _: ProxyId) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn check_access(&self) -> Result<(), SecretError> {
        Ok(())
    }
    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.mcp_secrets(server)
    }
    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        self.0.set_mcp_secrets(server, value)
    }
    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        self.0.delete_mcp_secrets(server)
    }
    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.session_secret()
    }
    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        self.0.set_session_secret(value)
    }
    fn delete_session_secret(&self) -> Result<(), SecretError> {
        self.0.delete_session_secret()
    }
}
