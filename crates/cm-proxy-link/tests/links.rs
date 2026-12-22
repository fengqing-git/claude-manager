//! Every supported link kind becomes exactly the expected Xray fragment (or native SOCKS5
//! settings), with the right summary.

mod samples;
mod support;

use cm_proxy_link::{CoreSpec, LinkError, LinkSecret, is_insecure, parse};
use samples::{Expected, Sample, UUID, VLESS_ENCRYPTION_KEY};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use support::{SERVER_LISTS, outbound_with, server};

fn check(samples: Vec<Sample>) {
    assert!(!samples.is_empty());
    for sample in samples {
        let case = sample.case;
        let parsed = parse(&sample.input).unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(parsed.protocol, sample.protocol, "{case}");
        assert_eq!(parsed.host.to_string(), sample.host, "{case}");
        assert_eq!(parsed.port.get(), sample.port, "{case}");
        assert_eq!(parsed.detail.as_deref(), sample.detail, "{case}");
        assert_eq!(parsed.name.as_deref(), sample.name, "{case}");
        match (parsed.secret, sample.expected) {
            (LinkSecret::Core(spec), Expected::Core(expected)) => {
                let stored: Value =
                    serde_json::from_str(spec.as_json()).expect("stored spec is JSON");
                assert_eq!(stored, expected, "{case}");
                assert_eq!(is_insecure(&spec), sample.is_insecure, "{case}");
                let reread = CoreSpec::from_json(spec.as_json())
                    .unwrap_or_else(|error| panic!("{case}: stored spec refused: {error}"));
                assert_eq!(reread, spec, "{case}");
                let summary = spec.summary();
                assert_eq!(summary.protocol, sample.protocol, "{case}");
                assert_eq!(summary.detail.as_deref(), sample.detail, "{case}");
                // A SOCKS5 server is dialed without Xray unless it is behind a front node.
                let has_front = spec.value()["outbounds"].get(1).is_some();
                assert!(!sample.protocol.is_native() || has_front, "{case}");
            }
            (LinkSecret::Socks(credentials), Expected::Socks(expected)) => {
                let credentials = credentials.as_ref().map(|credentials| {
                    (
                        credentials.username.as_str(),
                        credentials.password.expose_secret(),
                    )
                });
                assert_eq!(credentials, expected, "{case}");
            }
            (secret, _) => panic!("{case}: unexpected kind {secret:?}"),
        }
    }
}

#[test]
fn reads_vless_links() {
    check(samples::vless());
}

#[test]
fn reads_vmess_links() {
    check(samples::vmess());
}

#[test]
fn reads_trojan_links() {
    check(samples::trojan());
}

#[test]
fn reads_shadowsocks_links() {
    check(samples::shadowsocks());
}

#[test]
fn reads_hysteria_links() {
    check(samples::hysteria());
}

#[test]
fn reads_http_links() {
    check(samples::http());
}

#[test]
fn reads_wireguard_links_and_profiles() {
    check(samples::wireguard());
}

#[test]
fn reads_socks5_links_and_bare_addresses() {
    check(samples::socks_links());
}

#[test]
fn reads_pasted_xray_json() {
    check(samples::pasted_json());
}

/// The flat one, or else the one in the protocol's own list.
#[test]
fn the_server_described_is_the_one_xray_connects_to() {
    let read = |protocol: &str, settings: &Value| {
        let outbound = outbound_with(protocol, settings);
        parse(&outbound.to_string()).map(|parsed| parsed.host.to_string())
    };
    let no_server = Err(LinkError::Missing("server"));
    for (protocol, own, other) in SERVER_LISTS {
        let mut settings = json!({ other: [server("other.example.com")] });
        assert_eq!(read(protocol, &settings), no_server, "{protocol}");
        settings[own] = json!([server("own.example.com")]);
        let host = read(protocol, &settings);
        assert_eq!(host, Ok("own.example.com".into()), "{protocol}");

        let mut flat = server("flat.example.com");
        flat[own] = settings[own].take();
        flat[other] = settings[other].take();
        let host = read(protocol, &flat);
        assert_eq!(host, Ok("flat.example.com".into()), "{protocol}");
    }
    for list in ["vnext", "servers"] {
        let settings = json!({ list: [server("own.example.com")] });
        assert_eq!(read("hysteria", &settings), no_server, "{list}");
    }
}

#[test]
fn users_beside_a_flat_address_do_not_count() {
    let encryption = format!("mlkem768x25519plus.native.0rtt.{VLESS_ENCRYPTION_KEY}");
    let outbound = json!({
        "protocol": "vless",
        "settings": {
            "address": "node.test", "port": 443, "id": UUID, "encryption": "none",
            "users": [{ "id": UUID, "flow": "xtls-rprx-vision", "encryption": encryption }],
        },
    });
    let parsed = parse(&outbound.to_string()).unwrap();
    assert_eq!(parsed.detail.as_deref(), Some("TCP"));
    let LinkSecret::Core(spec) = parsed.secret else {
        panic!("not a core proxy");
    };
    assert!(is_insecure(&spec));
}

#[test]
fn wireguard_dns_servers_come_from_remote_dns() {
    let parsed = parse(&samples::wireguard()[0].input).unwrap();
    let LinkSecret::Core(spec) = parsed.secret else {
        panic!("not a core proxy");
    };
    assert_eq!(
        spec.dns_servers(),
        ["1.1.1.1".parse::<std::net::IpAddr>().unwrap()]
    );
    assert_eq!(spec.value()["outbounds"][0]["tag"], "proxy");
    let parsed = parse(&samples::vless()[0].input).unwrap();
    let LinkSecret::Core(spec) = parsed.secret else {
        panic!("not a core proxy");
    };
    assert!(spec.dns_servers().is_empty());
}

#[test]
fn stored_chains_put_the_entry_first() {
    let spec = CoreSpec::from_json(
        r#"{"outbounds":[{"protocol":"socks","tag":"proxy-1","settings":{"address":"10.0.0.1","port":1080}},
            {"protocol":"trojan","tag":"proxy","settings":{"address":"t.example.com","port":443,"password":"p"},
             "streamSettings":{"security":"tls","sockopt":{"dialerProxy":"proxy-1"}}}]}"#,
    )
    .unwrap();
    let value = spec.value();
    assert_eq!(value["outbounds"][0]["tag"], "proxy");
    assert_eq!(value["outbounds"][1]["tag"], "proxy-1");
}

#[test]
fn surrounding_whitespace_is_ignored() {
    let sample = &samples::trojan()[0];
    let parsed = parse(&format!("\n  {}\t\n", sample.input)).unwrap();
    assert_eq!(parsed.host.to_string(), sample.host);
}

#[test]
fn names_are_cleaned_and_capped() {
    let long = "%E5%90%8D".repeat(80);
    let parsed = parse(&format!(
        "trojan://pw@t.example.com:443#%20%07Tokyo{long}%0A"
    ))
    .unwrap();
    let name = parsed.name.unwrap();
    assert!(name.starts_with("Tokyo"));
    assert_eq!(name.chars().count(), 64);
    assert!(!name.chars().any(char::is_control));
}
