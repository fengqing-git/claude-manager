//! Backups holding proxies that are not SOCKS5: version 2 only then, the node kept with the
//! rest of the secrets, and what a backup may not claim about one.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use cm_model::{Host, Proxy, ProxyId, ProxyName, ProxyProtocol};
use jiff::Timestamp;
use serde_json::json;

use super::Payload;
use crate::backup::error::BackupError;
use crate::backup::fixtures::{decode_value, json_of, payload, settings};

const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";

fn node() -> cm_proxy_link::CoreSpec {
    match cm_proxy_link::parse(TROJAN).unwrap().secret {
        cm_proxy_link::LinkSecret::Core(spec) => spec,
        cm_proxy_link::LinkSecret::Socks(_) => panic!("expected a node"),
    }
}

fn with_node() -> Payload {
    let mut settings = settings();
    let osaka = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("osaka").unwrap(),
        host: Host::parse("node.example.com").unwrap(),
        port: NonZeroU16::new(443).unwrap(),
        has_credentials: false,
        protocol: ProxyProtocol::Trojan,
        detail: node().summary().detail.clone(),
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    let cores = BTreeMap::from([(osaka.id, node())]);
    settings.proxies.push(osaka);
    Payload::new(settings, BTreeMap::new(), cores, Timestamp::UNIX_EPOCH).unwrap()
}

fn node_index(json: &serde_json::Value) -> usize {
    json["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .position(|proxy| proxy["name"] == "osaka")
        .unwrap()
}

#[test]
fn a_node_makes_a_version_2_backup_that_keeps_it() {
    let payload = with_node();
    let json = json_of(&payload);
    assert_eq!(json["version"], 2);
    let index = node_index(&json);
    let osaka = &json["proxies"][index];
    assert_eq!(osaka["protocol"], "trojan");
    assert_eq!(osaka["core"], node().as_json());
    assert!(osaka["credentials"].is_null());
    let tokyo = &json["proxies"][1 - index];
    assert!(
        tokyo.get("protocol").is_none() && tokyo.get("core").is_none(),
        "a SOCKS5 proxy looks as before"
    );
    assert!(!format!("{payload:?}").contains("trojan-secret-pass"));

    let decoded = decode_value(&json).unwrap();
    assert_eq!(decoded.version, 2);
    let restored = decoded
        .proxies
        .iter()
        .find(|proxy| proxy.name.as_str() == "osaka")
        .unwrap();
    assert_eq!(restored.protocol, ProxyProtocol::Trojan);
    assert_eq!(
        restored.core.as_ref().unwrap().spec().unwrap().as_json(),
        node().as_json()
    );
    assert_eq!(decoded.summary(), payload.summary());
}

#[test]
fn version_1_backups_still_read_and_never_hold_a_node() {
    let socks_only = json_of(&payload());
    assert_eq!(socks_only["version"], 1);
    assert!(decode_value(&socks_only).is_ok());

    let mut json = json_of(&with_node());
    json["version"] = json!(1);
    assert!(matches!(decode_value(&json), Err(BackupError::Corrupt(_))));
}

#[test]
fn a_backup_may_not_misstate_a_node() {
    let original = json_of(&with_node());
    let index = node_index(&original);
    let broken = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut json = original.clone();
        change(&mut json["proxies"][index]);
        matches!(decode_value(&json), Err(BackupError::Corrupt(_)))
    };
    assert!(broken(&|proxy| {
        proxy.as_object_mut().unwrap().remove("core");
    }));
    assert!(broken(&|proxy| proxy["protocol"] = json!("vless")));
    assert!(broken(&|proxy| proxy["protocol"] = json!("socks5")));
    assert!(broken(&|proxy| {
        proxy["credentials"] = json!({"username": "u", "password": "p"});
    }));
    assert!(broken(&|proxy| {
        proxy["core"] = json!(r#"{"outbounds":[{"protocol":"freedom","tag":"proxy"}]}"#);
    }));
    assert!(broken(&|proxy| proxy["detail"] = json!("TLS\nWebSocket")));
    let mut json = original.clone();
    json["proxies"][index]["core"] = json!("trojan-secret-pass is not JSON");
    let error = decode_value(&json).unwrap_err();
    let chain = crate::errors::Chain(&error).to_string();
    assert!(!chain.contains("trojan-secret-pass"), "{chain}");
}
