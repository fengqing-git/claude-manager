//! What a proxy record connects through: SOCKS5 dialed by the network gateway itself, or a
//! node run by the bundled Xray-core. Loads secrets from the Keychain (or the hidden-proxy
//! store) and never logs them.

use std::sync::Arc;

use cm_instance::ProxyConfig;
use cm_model::{Proxy, ProxyId, authority};
use cm_platform::SecretStore;
use cm_proto::{ApiError, DraftProxy, ErrorCode};
use cm_proxy_link::{CoreSpec, LinkSecret};
use sha2::{Digest, Sha256};

use crate::errors::api;
use crate::store_handle::StoreHandle;

/// Where a proxy's traffic goes.
pub(crate) enum Upstream {
    /// The gateway (or the exit check, or cm-ssh) speaks SOCKS5 to this server itself.
    Socks(ProxyConfig),
    /// Xray-core runs this node behind a local SOCKS5 inbound.
    Core(CoreUpstream),
}

#[allow(dead_code, reason = "read by the engine supervisor, still a stub")]
pub(crate) struct CoreUpstream {
    pub(crate) spec: CoreSpec,
    /// Names the node in errors. A hidden proxy's label is neutral.
    pub(crate) label: String,
    /// Derived from the node's secrets, stable across restarts: what exit tokens, location
    /// caches and running cores are keyed by.
    pub(crate) key: [u8; 32],
}

impl Upstream {
    pub(crate) fn is_core(&self) -> bool {
        matches!(self, Self::Core(_))
    }
}

/// A saved proxy (hidden ones included) and what it connects through. A hidden proxy's
/// address and node come from its own secret; its label is its neutral name.
pub(crate) async fn load(
    store: &StoreHandle,
    secrets: &Arc<dyn SecretStore>,
    id: ProxyId,
) -> Result<(Proxy, Upstream), ApiError> {
    let (proxy, is_hidden) = store
        .call(move |store| store.any_proxy(id))
        .await?
        .ok_or_else(|| ApiError::not_found("proxy", id))?;
    if is_hidden {
        let hidden = crate::hidden_proxy::load(secrets, id).await?;
        let upstream = hidden.upstream(proxy.name.as_str());
        return Ok((proxy, upstream));
    }
    if proxy.protocol.is_native() {
        let credentials = if proxy.has_credentials {
            let secrets = Arc::clone(secrets);
            let stored = tokio::task::spawn_blocking(move || secrets.proxy_credentials(id))
                .await
                .map_err(api)?
                .map_err(api)?;
            if stored.is_none() {
                // The proxy then refuses the connection, which reports proxy_auth_failed.
                tracing::warn!(proxy = %id, "the proxy's saved password is missing; trying without it");
            }
            stored
        } else {
            None
        };
        let config = crate::proxy_check::config(&proxy, credentials.as_ref());
        return Ok((proxy, Upstream::Socks(config)));
    }
    let (secrets, saved) = (Arc::clone(secrets), proxy.clone());
    let spec = tokio::task::spawn_blocking(move || saved_core(secrets.as_ref(), &saved))
        .await
        .map_err(api)??;
    let upstream = Upstream::Core(CoreUpstream {
        key: key_of(&spec),
        spec,
        label: authority(&proxy.host, proxy.port),
    });
    Ok((proxy, upstream))
}

/// The node of a proxy that is not SOCKS5, checked again: the rules may be stricter than when
/// it was saved. Blocking.
pub(crate) fn saved_core(secrets: &dyn SecretStore, proxy: &Proxy) -> Result<CoreSpec, ApiError> {
    let stored = secrets.proxy_core(proxy.id).map_err(api)?.ok_or_else(|| {
        ApiError::new(
            ErrorCode::KeychainFailed,
            "the proxy's settings are missing",
        )
    })?;
    let json = std::str::from_utf8(&stored).map_err(|_| {
        ApiError::new(
            ErrorCode::KeychainFailed,
            "the proxy's settings are unreadable",
        )
    })?;
    CoreSpec::from_json(json).map_err(|error| {
        crate::handlers::proxies::link_error(error).with_param("proxy", proxy.name.as_str())
    })
}

/// What unsaved settings from the editor connect through, and the label for their errors.
pub(crate) fn draft(params: &DraftProxy) -> Result<(Upstream, String), ApiError> {
    if let Some(link) = &params.link {
        let parsed = cm_proxy_link::parse(link).map_err(crate::handlers::proxies::link_error)?;
        let label = authority(&parsed.host, parsed.port);
        let upstream = match parsed.secret {
            LinkSecret::Socks(credentials) => Upstream::Socks(crate::proxy_check::draft_config(
                &parsed.host,
                parsed.port,
                credentials.as_ref(),
            )),
            LinkSecret::Core(spec) => Upstream::Core(CoreUpstream {
                key: key_of(&spec),
                spec,
                label: label.clone(),
            }),
        };
        return Ok((upstream, label));
    }
    let host = cm_model::Host::parse(&params.host).map_err(crate::errors::api)?;
    let port = std::num::NonZeroU16::new(params.port)
        .ok_or_else(|| crate::errors::api(cm_model::ValidationError::Port))?;
    if let Some(credentials) = &params.credentials {
        credentials.validate().map_err(crate::errors::api)?;
    }
    let config = crate::proxy_check::draft_config(&host, port, params.credentials.as_ref());
    Ok((Upstream::Socks(config), authority(&host, port)))
}

/// What a node's caches and running core are keyed by: a hash of its whole definition.
pub(crate) fn key_of(spec: &CoreSpec) -> [u8; 32] {
    Sha256::digest(spec.as_json().as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use cm_model::{ProxyName, ProxyProtocol};
    use cm_platform::MemoryStore;
    use jiff::Timestamp;

    use super::*;

    const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com";

    fn node() -> CoreSpec {
        match cm_proxy_link::parse(TROJAN).unwrap().secret {
            LinkSecret::Core(spec) => spec,
            LinkSecret::Socks(_) => panic!("expected a node"),
        }
    }

    fn saved(store: &mut cm_store::Store) -> Proxy {
        let proxy = Proxy {
            id: ProxyId::generate(),
            name: ProxyName::parse("Tokyo").unwrap(),
            host: cm_model::Host::parse("node.example.com").unwrap(),
            port: std::num::NonZeroU16::new(443).unwrap(),
            has_credentials: false,
            protocol: ProxyProtocol::Trojan,
            detail: None,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        store.create_proxy(&proxy).unwrap();
        proxy
    }

    #[tokio::test]
    async fn a_node_loads_from_its_own_secret() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let proxy = saved(&mut store);
        let store = StoreHandle::new(store);
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());

        let error = load(&store, &secrets, proxy.id).await.err().unwrap();
        assert_eq!(
            error.code,
            ErrorCode::KeychainFailed,
            "a missing node is no SOCKS5 proxy"
        );

        secrets
            .set_proxy_core(proxy.id, node().as_json().as_bytes())
            .unwrap();
        let (loaded, upstream) = load(&store, &secrets, proxy.id).await.unwrap();
        assert_eq!(loaded.protocol, ProxyProtocol::Trojan);
        let Upstream::Core(core) = upstream else {
            panic!("a node runs in Xray");
        };
        assert_eq!(core.label, "node.example.com:443");
        assert_eq!(core.key, key_of(&node()));
        assert_eq!(core.spec.as_json(), node().as_json());

        secrets
            .set_proxy_core(proxy.id, br#"{"outbounds":[]}"#)
            .unwrap();
        let error = load(&store, &secrets, proxy.id).await.err().unwrap();
        assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
    }

    #[tokio::test]
    async fn a_saved_node_is_checked_by_the_names_xray_reads() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let proxy = saved(&mut store);
        let store = StoreHandle::new(store);
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        let load_changed = async |from: &str, to: &str| {
            let json = node().as_json().replacen(from, to, 1);
            assert_ne!(json, node().as_json());
            secrets.set_proxy_core(proxy.id, json.as_bytes()).unwrap();
            load(&store, &secrets, proxy.id).await
        };

        let (_, upstream) = load_changed("serverName", "ServerName").await.unwrap();
        let Upstream::Core(core) = upstream else {
            panic!("a node runs in Xray");
        };
        assert_eq!(core.spec.as_json(), node().as_json(), "the same node");

        let network = r#""network":"raw""#;
        for (added, reason, setting) in [
            (
                r#","SockOpt":{"MARK":1}"#,
                "forbidden_setting",
                Some("mark"),
            ),
            (
                r#","FinalMask":{"udp":[{"Type":"realm"}]}"#,
                "forbidden_mask",
                Some("realm"),
            ),
            (r#","Network":"raw""#, "repeated_setting", None),
        ] {
            let error = load_changed(network, &format!("{network}{added}"))
                .await
                .err()
                .unwrap();
            assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
            assert_eq!(error.param("reason"), Some(reason));
            assert_eq!(error.param("setting"), setting);
            assert_eq!(error.param("proxy"), Some(proxy.name.as_str()));
        }
    }

    #[tokio::test]
    async fn a_hidden_node_is_named_neutrally() {
        let mut store = cm_store::Store::open_in_memory().unwrap();
        let id = ProxyId::generate();
        let row = crate::hidden_proxy::row(id, false, Timestamp::UNIX_EPOCH);
        let records = cm_store::RestoreRecords {
            proxies: vec![row.clone()],
            instances: Vec::new(),
            folders: Vec::new(),
            port_forwards: Vec::new(),
            next_slot: store.next_slot().unwrap(),
            preferences: store.load_preferences().unwrap(),
            restored_at: Timestamp::UNIX_EPOCH,
        };
        let mut staged = store.stage_restore(&records).unwrap();
        staged.hide_proxy(id).unwrap();
        staged.commit().unwrap();
        let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        let hidden = crate::hidden_proxy::HiddenProxy::with_core(node()).unwrap();
        crate::hidden_proxy::write(secrets.as_ref(), id, &hidden).unwrap();

        let (loaded, upstream) = load(&StoreHandle::new(store), &secrets, id).await.unwrap();
        assert_eq!(
            loaded.protocol,
            ProxyProtocol::Socks5,
            "the row says nothing"
        );
        let Upstream::Core(core) = upstream else {
            panic!("a node runs in Xray");
        };
        assert_eq!(core.label, row.name.as_str());
        assert!(!core.label.contains("node.example.com"));
    }

    #[test]
    fn drafts_with_a_link_run_where_the_link_says() {
        let draft = |link: &str| DraftProxy {
            host: String::new(),
            port: 0,
            credentials: None,
            link: Some(link.to_owned()),
        };
        let (upstream, label) = draft_upstream(&draft(TROJAN));
        assert!(upstream.is_core());
        assert_eq!(label, "node.example.com:443");
        let (upstream, _) = draft_upstream(&draft("socks5://u:p@127.0.0.1:1080"));
        assert!(!upstream.is_core());
    }

    fn draft_upstream(params: &DraftProxy) -> (Upstream, String) {
        match draft(params) {
            Ok(found) => found,
            Err(error) => panic!("{error:?}"),
        }
    }
}
