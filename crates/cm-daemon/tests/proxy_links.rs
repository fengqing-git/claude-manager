//! Proxies defined by a share link or Xray JSON through the daemon's API: what is stored
//! (the record keeps protocol, server and a secret-free detail; the node goes to the secret
//! store as `proxy-core:<id>`), replacing one kind of definition with the other, and removing
//! one. Nothing here starts Xray.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::{ProxyCredentials, ProxyProtocol};
use cm_platform::SecretStore;
use cm_proto::{
    CredentialsChange, ErrorCode, NewProxy, ProxyLink, ProxyPatch, ProxyTarget, UpdateProxy, method,
};
use common::TestDaemon;

const UUID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";
const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";

fn vless() -> String {
    format!(
        "vless://{UUID}@vless.example.com:8443?encryption=none&security=tls\
         &sni=vless.example.com&type=ws&path=%2Fws&host=cdn.example.com#Osaka"
    )
}

fn by_link(name: &str, link: &str) -> NewProxy {
    NewProxy {
        name: name.into(),
        host: String::new(),
        port: 0,
        credentials: None,
        link: Some(link.into()),
    }
}

fn link_patch(link: &str) -> UpdateProxy {
    UpdateProxy {
        id: cm_model::ProxyId::generate(),
        patch: ProxyPatch {
            link: Some(link.into()),
            ..ProxyPatch::default()
        },
        credentials: CredentialsChange::Keep,
    }
}

fn stored_core(daemon: &TestDaemon, id: cm_model::ProxyId) -> Option<String> {
    daemon
        .secrets
        .proxy_core(id)
        .unwrap()
        .map(|json| String::from_utf8(json.to_vec()).unwrap())
}

#[tokio::test]
async fn a_link_defines_the_whole_proxy_and_its_node_stays_secret() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let preview = client
        .call::<method::ProxyParseLink>(ProxyLink { link: vless() })
        .await
        .unwrap();
    let proxy = client
        .call::<method::ProxyCreate>(by_link("Osaka", &vless()))
        .await
        .unwrap();
    assert_eq!(proxy.protocol, ProxyProtocol::Vless);
    assert_eq!(proxy.host.to_string(), "vless.example.com");
    assert_eq!(proxy.port.get(), 8443);
    assert_eq!(proxy.detail, preview.detail);
    assert!(proxy.detail.is_some());
    assert!(
        !proxy.has_credentials,
        "a node's secrets are not SOCKS5 credentials"
    );
    let listed = client.call::<method::ProxyList>(()).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].id, listed[0].protocol, &listed[0].detail),
        (proxy.id, ProxyProtocol::Vless, &proxy.detail),
        "the record keeps what was saved"
    );
    let shown = serde_json::to_string(&proxy).unwrap();
    assert!(!shown.contains(UUID) && !shown.contains("/ws"), "{shown}");

    let core = stored_core(&daemon, proxy.id).unwrap();
    assert!(core.contains(UUID));
    assert!(
        daemon
            .secrets
            .proxy_credentials(proxy.id)
            .unwrap()
            .is_none()
    );

    // A SOCKS5 link is dialed by the gateway itself, as before.
    let socks = client
        .call::<method::ProxyCreate>(by_link(
            "Tokyo",
            "socks5://link-user:link-pass@127.0.0.1:1080",
        ))
        .await
        .unwrap();
    assert_eq!(socks.protocol, ProxyProtocol::Socks5);
    assert!(socks.has_credentials && socks.detail.is_none());
    assert_eq!(
        daemon
            .secrets
            .proxy_credentials(socks.id)
            .unwrap()
            .unwrap()
            .username,
        "link-user"
    );
    assert!(stored_core(&daemon, socks.id).is_none());
}

#[tokio::test]
async fn previews_say_when_a_node_sends_its_secrets_without_tls() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let preview = |link: &str| {
        let client = &client;
        let link = link.to_owned();
        async move {
            client
                .call::<method::ProxyParseLink>(ProxyLink { link })
                .await
                .unwrap()
        }
    };
    let checked = preview(TROJAN).await;
    assert_eq!(checked.protocol, ProxyProtocol::Trojan);
    assert!(!checked.insecure && !checked.has_credentials);
    // Only a node on this computer or the local network may go without TLS.
    let plain = preview(&format!(
        "vless://{UUID}@192.168.1.20:8080?encryption=none&security=none"
    ))
    .await;
    assert_eq!(plain.protocol, ProxyProtocol::Vless);
    assert!(plain.insecure);
    let socks = preview("socks5://u:p@127.0.0.1:1080").await;
    assert!(socks.has_credentials && !socks.insecure);
}

#[tokio::test]
async fn a_link_with_an_address_or_credentials_is_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let mixed = [
        NewProxy {
            host: "127.0.0.1".into(),
            ..by_link("A", TROJAN)
        },
        NewProxy {
            port: 1080,
            ..by_link("B", TROJAN)
        },
        NewProxy {
            credentials: Some(ProxyCredentials {
                username: "u".into(),
                password: "p".into(),
            }),
            ..by_link("C", TROJAN)
        },
    ];
    for params in mixed {
        let error = client
            .call::<method::ProxyCreate>(params)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{error:?}");
    }
    let error = client
        .call::<method::ProxyCreate>(by_link("D", "naive+https://user:pass@example.com:443"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
    assert!(!format!("{error:?}").contains("pass@"), "{error:?}");
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_link_refused_for_a_setting_says_which() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let json = |stream: &str| {
        format!(
            r#"{{"protocol":"trojan","settings":{{"address":"node.example.com","port":443,
               "password":"trojan-secret-pass"}},"streamSettings":{{"security":"tls",{stream}}}}}"#
        )
    };
    for (stream, reason, setting) in [
        (
            r#""sockopt":{"domainstrategy":"UseIP"}"#,
            Some("forbidden_setting"),
            Some("domainStrategy"),
        ),
        (
            r#""finalmask":{"udp":[{"type":"udphop","settings":{"remotePorts":"env:PORTS"}}]}"#,
            Some("environment_value"),
            Some("remotePorts"),
        ),
        (
            r#""finalmask":{"udp":[{"type":"Realm","settings":{}}]}"#,
            Some("forbidden_mask"),
            Some("realm"),
        ),
        (
            r#""network":"raw","Network":"ws""#,
            Some("repeated_setting"),
            None,
        ),
        (r#""network":"carrier-pigeon""#, None, None),
    ] {
        let error = client
            .call::<method::ProxyParseLink>(ProxyLink { link: json(stream) })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::ProxyLinkInvalid);
        assert_eq!(error.param("reason"), reason, "{stream}");
        assert_eq!(error.param("setting"), setting, "{stream}");
        assert!(!format!("{error:?}").contains("secret"), "{error:?}");
    }
}

#[tokio::test]
async fn replacing_a_definition_keeps_only_the_secret_it_needs() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let created = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "Route".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: Some(ProxyCredentials {
                username: "socks-user".into(),
                password: "socks-pass".into(),
            }),
            link: None,
        })
        .await
        .unwrap();
    let id = created.id;

    // SOCKS5 to a node: the credentials go.
    let node = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch(TROJAN)
        })
        .await
        .unwrap();
    assert_eq!(node.protocol, ProxyProtocol::Trojan);
    assert_eq!(
        (node.host.to_string(), node.port.get()),
        ("node.example.com".into(), 443)
    );
    assert!(!node.has_credentials);
    assert_eq!(node.name.as_str(), "Route", "the name stays");
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());
    assert!(
        stored_core(&daemon, id)
            .unwrap()
            .contains("trojan-secret-pass")
    );

    // Its server and secrets change only with a new link; its name changes as ever.
    for patch in [
        ProxyPatch {
            host: Some("127.0.0.1".into()),
            ..ProxyPatch::default()
        },
        ProxyPatch {
            port: Some(1081),
            ..ProxyPatch::default()
        },
    ] {
        let error = client
            .call::<method::ProxyUpdate>(UpdateProxy {
                id,
                patch,
                credentials: CredentialsChange::Keep,
            })
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }
    let error = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch::default(),
            credentials: CredentialsChange::Clear,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let error = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch {
                link: Some(vless()),
                host: Some("127.0.0.1".into()),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Keep,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let renamed = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            patch: ProxyPatch {
                name: Some("Renamed".into()),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Keep,
        })
        .await
        .unwrap();
    assert_eq!(renamed.protocol, ProxyProtocol::Trojan);

    // A node to another node.
    let other = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch(&vless())
        })
        .await
        .unwrap();
    assert_eq!(other.protocol, ProxyProtocol::Vless);
    assert!(stored_core(&daemon, id).unwrap().contains(UUID));

    // Back to SOCKS5: the node goes.
    let socks = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch("socks5://again-user:again-pass@127.0.0.1:1082")
        })
        .await
        .unwrap();
    assert_eq!(socks.protocol, ProxyProtocol::Socks5);
    assert_eq!((socks.port.get(), socks.detail.clone()), (1082, None));
    assert!(socks.has_credentials);
    assert!(stored_core(&daemon, id).is_none());
    assert_eq!(
        daemon
            .secrets
            .proxy_credentials(id)
            .unwrap()
            .unwrap()
            .username,
        "again-user"
    );

    // SOCKS5 without credentials over SOCKS5 with them clears them.
    let bare = client
        .call::<method::ProxyUpdate>(UpdateProxy {
            id,
            ..link_patch("socks5://127.0.0.1:1083")
        })
        .await
        .unwrap();
    assert!(!bare.has_credentials);
    assert!(daemon.secrets.proxy_credentials(id).unwrap().is_none());
}

#[tokio::test]
async fn removing_a_node_removes_its_secret() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(by_link("Osaka", &vless()))
        .await
        .unwrap();
    assert!(stored_core(&daemon, proxy.id).is_some());
    client
        .call::<method::ProxyDelete>(ProxyTarget { id: proxy.id })
        .await
        .unwrap();
    assert!(stored_core(&daemon, proxy.id).is_none());
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn deleting_an_account_with_its_node_removes_the_secret_too() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(by_link("Osaka", &vless()))
        .await
        .unwrap();
    let account = common::create_instance(&client, "Work", Some(proxy.id)).await;
    client
        .call::<method::InstanceDelete>(cm_proto::DeleteInstance {
            id: account.instance.id,
            confirm: account.instance.slot.command(),
            delete_proxy: true,
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::ProxyList>(())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(stored_core(&daemon, proxy.id).is_none());
}
