//! Backups holding proxies that run in Xray: version 2 only with one that is not SOCKS5,
//! version 3 only with a SOCKS5 server behind a front node, the node kept with the rest of the
//! secrets, and what a backup may not claim about one.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use cm_model::ProxyProtocol;
use cm_proxy_link::CoreSpec;
use jiff::Timestamp;
use serde_json::json;

use super::Payload;
use crate::backup::error::BackupError;
use crate::backup::fixtures::{
    decode_value, fronted_socks, json_of, node_of, payload, proxy_of, settings,
};

const TROJAN: &str = "trojan://trojan-secret-pass@node.example.com:443?sni=node.example.com#Tokyo";
/// A SOCKS5 server as a node of its own, which the network gateway dials itself instead.
const LONE_SOCKS: &str = r#"{"outbounds":[{"protocol":"socks","tag":"proxy",
  "settings":{"address":"203.0.113.9","port":1080}}]}"#;

fn node() -> CoreSpec {
    node_of(TROJAN)
}

/// The usual backup with these proxies too.
fn with(nodes: &[(&str, CoreSpec)]) -> Payload {
    let mut settings = settings();
    let mut cores = BTreeMap::new();
    for (name, node) in nodes {
        let proxy = proxy_of(name, node);
        cores.insert(proxy.id, node.clone());
        settings.proxies.push(proxy);
    }
    Payload::new(settings, BTreeMap::new(), cores, Timestamp::UNIX_EPOCH).unwrap()
}

fn with_node() -> Payload {
    with(&[("osaka", node())])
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

#[test]
fn a_socks5_server_behind_a_front_node_makes_a_version_3_backup() {
    let payload = with(&[("osaka", fronted_socks())]);
    let json = json_of(&payload);
    assert_eq!(json["version"], 3);
    let osaka = &json["proxies"][node_index(&json)];
    assert_eq!(osaka["detail"], "chained");
    assert_eq!(osaka["core"], fronted_socks().as_json());
    assert!(osaka["credentials"].is_null(), "the node has them");
    let shown = format!("{payload:?}");
    assert!(!shown.contains("static-secret-pass") && !shown.contains("front-secret-pass"));

    let decoded = decode_value(&json).unwrap();
    assert_eq!(decoded.version, 3);
    let restored = decoded
        .proxies
        .iter()
        .find(|proxy| proxy.name.as_str() == "osaka")
        .unwrap();
    assert_eq!(restored.protocol, ProxyProtocol::Socks5);
    assert_eq!(
        restored.core.as_ref().unwrap().spec().unwrap().as_json(),
        fronted_socks().as_json()
    );
    assert_eq!(decoded.summary(), payload.summary());

    let mixed = json_of(&with(&[("osaka", node()), ("static", fronted_socks())]));
    assert_eq!(mixed["version"], 3, "one such proxy is enough");
    assert!(decode_value(&mixed).is_ok());
}

#[test]
fn a_backup_may_not_misstate_a_front_node() {
    let original = json_of(&with(&[("osaka", fronted_socks())]));
    let index = node_index(&original);
    for version in [1, 2] {
        let mut json = original.clone();
        json["version"] = json!(version);
        assert!(
            matches!(decode_value(&json), Err(BackupError::Corrupt(_))),
            "version {version}"
        );
    }
    let broken = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut json = original.clone();
        change(&mut json["proxies"][index]);
        matches!(decode_value(&json), Err(BackupError::Corrupt(_)))
    };
    assert!(broken(&|proxy| proxy["protocol"] = json!("vless")));
    assert!(broken(&|proxy| proxy["core"] = json!(node().as_json())));
    assert!(broken(&|proxy| {
        proxy["credentials"] = json!({"username": "u", "password": "p"});
    }));
    assert!(broken(&|proxy| proxy["core"] = json!(LONE_SOCKS)));

    // The node says itself that it has a front node, so losing the description loses nothing.
    assert!(!broken(&|proxy| {
        proxy.as_object_mut().unwrap().remove("detail");
    }));
    // An older App leaves out the node: the backup reads, and its proxy is refused when used.
    let mut without_node = original.clone();
    without_node["version"] = json!(1);
    without_node["proxies"][index]
        .as_object_mut()
        .unwrap()
        .remove("core");
    assert!(decode_value(&without_node).is_ok());
}
