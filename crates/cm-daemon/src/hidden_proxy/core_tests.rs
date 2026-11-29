//! Hidden proxies that are Xray nodes: their blob, and what they connect through.

use cm_model::{ProxyId, ProxyProtocol};
use cm_platform::{MemoryStore, SecretStore};
use cm_proxy_link::LinkSecret;

use super::*;

const UUID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";

fn trojan() -> HiddenProxy {
    let link = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";
    HiddenProxy::from_link(cm_proxy_link::parse(link).unwrap()).unwrap()
}

#[test]
fn a_node_round_trips_through_the_secret_store() {
    let secrets = MemoryStore::new();
    let id = ProxyId::generate();
    let proxy = trojan();
    assert_eq!(proxy.protocol(), ProxyProtocol::Trojan);
    assert!(proxy.credentials.is_none());
    write(&secrets, id, &proxy).unwrap();

    let stored = secrets.hidden_proxy(id).unwrap().unwrap();
    let blob: serde_json::Value = serde_json::from_slice(&stored).unwrap();
    assert_eq!(blob["version"], 2);
    assert_eq!(blob["host"], "node.example.com");
    assert!(
        blob["core"]["outbounds"].is_array(),
        "the node is kept as JSON, not a string"
    );

    let read = read(&secrets, id).unwrap();
    assert_eq!(read.protocol(), ProxyProtocol::Trojan);
    assert_eq!(
        (read.host.to_string(), read.port.get()),
        ("node.example.com".into(), 443)
    );
    assert_eq!(
        read.core.as_ref().unwrap().as_json(),
        proxy.core.as_ref().unwrap().as_json()
    );
    assert_eq!(format!("{read:?}"), "HiddenProxy { .. }");
    let Upstream::Core(core) = read.upstream("managed-0123") else {
        panic!("a node runs in Xray");
    };
    assert_eq!(core.label, "managed-0123");
    assert_eq!(core.key, crate::proxy_upstream::key_of(&core.spec));
}

#[test]
fn a_socks5_link_stays_in_the_original_form() {
    let link = cm_proxy_link::parse("socks5://link-user:link-pass@203.0.113.9:1080").unwrap();
    assert!(matches!(link.secret, LinkSecret::Socks(Some(_))));
    let proxy = HiddenProxy::from_link(link).unwrap();
    assert_eq!(proxy.protocol(), ProxyProtocol::Socks5);
    let secrets = MemoryStore::new();
    let id = ProxyId::generate();
    write(&secrets, id, &proxy).unwrap();
    let blob: serde_json::Value =
        serde_json::from_slice(&secrets.hidden_proxy(id).unwrap().unwrap()).unwrap();
    assert_eq!(
        blob,
        serde_json::json!({"host": "203.0.113.9", "port": 1080,
            "username": "link-user", "password": "link-pass"}),
        "older versions read it"
    );
    assert!(matches!(
        read(&secrets, id).unwrap().upstream("x"),
        Upstream::Socks(_)
    ));
}

#[test]
fn mixed_or_unversioned_node_blobs_are_unreadable_without_showing_them() {
    let secrets = MemoryStore::new();
    let id = ProxyId::generate();
    let core = trojan().core.unwrap();
    for blob in [
        format!(
            r#"{{"host":"node.example.com","port":443,"core":{}}}"#,
            core.as_json()
        ),
        format!(
            r#"{{"version":2,"host":"node.example.com","port":443,"username":"u","password":"p","core":{}}}"#,
            core.as_json()
        ),
        format!(
            r#"{{"version":3,"host":"node.example.com","port":443,"core":{}}}"#,
            core.as_json()
        ),
        r#"{"version":2,"host":"node.example.com","port":443}"#.to_owned(),
        format!(
            r#"{{"version":2,"host":"node.example.com","port":443,"core":{{"outbounds":[{{"protocol":"freedom","tag":"proxy","settings":{{"id":"{UUID}"}}}}]}}}}"#
        ),
    ] {
        secrets.set_hidden_proxy(id, blob.as_bytes()).unwrap();
        let error = read(&secrets, id).unwrap_err();
        assert_eq!(error.code, ErrorCode::KeychainFailed);
        let shown = format!("{error:?}");
        assert!(
            !shown.contains("trojan-secret-pass") && !shown.contains(UUID),
            "{shown}"
        );
    }
}

#[test]
fn the_largest_node_fits_one_windows_credential() {
    let padding = "p".repeat(cm_proxy_link::MAX_SPEC);
    let link = format!("trojan://{padding}@{}.example.com:443", "h".repeat(60));
    match cm_proxy_link::parse(&link) {
        Ok(parsed) => {
            let proxy = HiddenProxy::from_link(parsed).unwrap();
            assert!(proxy.encode().len() <= MAX_STORED);
        }
        Err(error) => assert_eq!(error, cm_proxy_link::LinkError::TooLong),
    }
    // A node just under the parser's limit, behind the longest server name, still fits.
    let server = format!("{}.example.com", vec!["a".repeat(63); 3].join("."));
    let mut password = String::new();
    let mut largest = None;
    for length in (64..cm_proxy_link::MAX_SPEC).step_by(16) {
        password = "p".repeat(length);
        let json = format!(
            r#"{{"protocol":"trojan","settings":{{"address":"{server}","port":443,"password":"{password}"}},"streamSettings":{{"network":"raw","security":"tls"}}}}"#
        );
        match cm_proxy_link::parse(&json) {
            Ok(parsed) => largest = Some(parsed),
            Err(_) => break,
        }
    }
    assert!(
        password.len() > 1000,
        "the probe reached the parser's limit"
    );
    let proxy = HiddenProxy::from_link(largest.unwrap()).unwrap();
    let secrets = MemoryStore::new();
    write(&secrets, ProxyId::generate(), &proxy).unwrap();
    assert!(proxy.encode().len() <= MAX_STORED);
}
