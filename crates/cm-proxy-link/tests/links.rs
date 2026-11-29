//! Every supported link kind becomes exactly the expected Xray fragment (or native SOCKS5
//! settings), with the right summary.

mod samples;

use cm_proxy_link::{CoreSpec, LinkSecret, is_insecure, parse};
use samples::{Expected, Sample};
use secrecy::ExposeSecret;
use serde_json::Value;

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
                assert!(!sample.protocol.is_native(), "{case}");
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
