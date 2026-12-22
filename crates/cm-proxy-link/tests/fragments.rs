//! Xray JSON refused when pasted or loaded from storage: anything that could leave through
//! something other than the node, read files or the environment, or break the single chain.

mod samples;
mod support;

use cm_proxy_link::{ChainProblem, CoreSpec, LinkError, parse};
use samples::{UUID, WG_PRIVATE, WG_PUBLIC};
use support::{assert_refused, forbidden, unsupported};

/// A VLESS outbound over TLS with `extra` spliced into its outbound, settings and stream.
fn vless(outbound: &str, settings: &str, stream: &str) -> String {
    format!(
        r#"{{"protocol":"vless","tag":"a","settings":{{"address":"n.example.com","port":443,
            "id":"{UUID}","encryption":"none"{settings}}},
            "streamSettings":{{"network":"raw","security":"tls"{stream}}}{outbound}}}"#
    )
}

fn wireguard(settings: &str) -> String {
    format!(
        r#"{{"protocol":"wireguard","settings":{{"secretKey":"{WG_PRIVATE}","address":["10.0.0.2/32"],
           "peers":[{{"publicKey":"{WG_PUBLIC}","endpoint":"w.example.com:51820"}}]{settings}}}}}"#
    )
}

#[test]
fn refuses_outbounds_that_could_leave_the_gateway() {
    assert_refused(&[
        ("{".into(), LinkError::Malformed),
        ("[1,2]".into(), LinkError::Malformed),
        (
            r#"{"protocol":"freedom","settings":{}}"#.into(),
            forbidden("protocol freedom"),
        ),
        (
            r#"{"protocol":"blackhole"}"#.into(),
            forbidden("protocol blackhole"),
        ),
        (r#"{"protocol":"dns"}"#.into(), forbidden("protocol dns")),
        (
            r#"{"protocol":"loopback"}"#.into(),
            forbidden("protocol loopback"),
        ),
        (
            r#"{"protocol":"teleport"}"#.into(),
            forbidden("unknown protocol"),
        ),
        (
            vless(r#","sendThrough":"10.0.0.9""#, "", ""),
            forbidden("sendThrough"),
        ),
        (
            vless(r#","targetStrategy":"UseIPv4""#, "", ""),
            forbidden("targetStrategy"),
        ),
        (
            vless(r#","comment":"x""#, "", ""),
            forbidden("an unknown field"),
        ),
        (
            vless("", "", r#","sockopt":{"interface":"en0"}"#),
            forbidden("interface"),
        ),
        (
            vless("", "", r#","sockopt":{"mark":255}"#),
            forbidden("mark"),
        ),
        (
            vless("", "", r#","sockopt":{"tproxy":"redirect"}"#),
            forbidden("tproxy"),
        ),
        (
            vless("", "", r#","sockopt":{"customSockopt":[]}"#),
            forbidden("customSockopt"),
        ),
        (
            vless("", "", r#","sockopt":{"domainStrategy":"UseIP"}"#),
            forbidden("domainStrategy"),
        ),
        (
            vless(
                "",
                "",
                r#","sockopt":{"addressPortStrategy":"SrvPortOnly"}"#,
            ),
            forbidden("addressPortStrategy"),
        ),
        (
            vless("", "", r#","sockopt":{"dialerProxy":"direct"}"#),
            LinkError::Chain(ChainProblem::MissingFront),
        ),
        (
            vless(
                "",
                "",
                r#","network":"xhttp","xhttpSettings":{"extra":{"downloadSettings":
                   {"sockopt":{"dialerProxy":"x"}}}}"#,
            ),
            forbidden("dialerProxy"),
        ),
        (
            vless("", r#","reverse":{"tag":"r"}"#, ""),
            forbidden("reverse"),
        ),
        (
            vless(
                "",
                "",
                r#","tlsSettings":{"certificates":[{"certificateFile":"/etc/ca.pem"}]}"#,
            ),
            forbidden("certificateFile"),
        ),
        (
            vless(
                "",
                "",
                r#","tlsSettings":{"certificates":[{"keyFile":"/k"}]}"#,
            ),
            forbidden("keyFile"),
        ),
        (
            vless("", "", r#","tlsSettings":{"masterKeyLog":"/tmp/k"}"#),
            forbidden("masterKeyLog"),
        ),
        (
            vless("", "", r#","tlsSettings":{"echSockopt":{}}"#),
            forbidden("echSockopt"),
        ),
        (
            vless(
                "",
                "",
                r#","tlsSettings":{"echConfigList":"a.com+https://1.1.1.1/dns-query"}"#,
            ),
            forbidden("echConfigList"),
        ),
        (
            vless(
                "",
                "",
                r#","finalmask":{"udp":[{"type":"realm","settings":{}}]}"#,
            ),
            LinkError::Mask("realm"),
        ),
        (
            vless(
                "",
                "",
                r#","finalmask":{"udp":[{"type":"xdns","settings":{}}]}"#,
            ),
            LinkError::Mask("xdns"),
        ),
        (
            vless(
                "",
                "",
                r#","finalmask":{"udp":[{"type":"noise","settings":{"script":"/tmp/n.lua"}}]}"#,
            ),
            forbidden("script"),
        ),
        (
            vless("", "", r#","address":"other.example.com""#),
            forbidden("address"),
        ),
        (
            vless("", "", "").replace(r#""network":"raw""#, r#""network":"xdrive""#),
            unsupported("network"),
        ),
        (
            vless("", "", "").replace(r#""security":"tls""#, r#""security":"xtls""#),
            unsupported("security"),
        ),
        (
            vless("", "", "").replace(r#""n.example.com""#, r#""env:HOME""#),
            LinkError::Environment("address"),
        ),
        (
            vless("", "", "").replace(r#","security":"tls""#, ""),
            unsupported("security=none"),
        ),
        (
            format!(r#"{{"outbounds":[{}],"routing":{{}}}}"#, vless("", "", "")),
            unsupported("routing"),
        ),
        (
            format!(
                r#"{{"outbounds":[{}],"dns_servers":[]}}"#,
                vless("", "", "")
            ),
            unsupported("an unknown field"),
        ),
        (
            format!(
                r#"{{"outbounds":[{},{}]}}"#,
                vless("", "", ""),
                vless("", "", "").replace(r#""tag":"a""#, r#""tag":"b""#)
            ),
            LinkError::Chain(ChainProblem::Unrelated),
        ),
        (
            format!(
                r#"{{"outbounds":[{},{}]}}"#,
                vless("", "", r#","sockopt":{"dialerProxy":"b"}"#),
                vless("", "", r#","sockopt":{"dialerProxy":"a"}"#)
                    .replace(r#""tag":"a""#, r#""tag":"b""#)
            ),
            LinkError::Chain(ChainProblem::Loop),
        ),
        (
            vless(
                r#","proxySettings":{"tag":"b"}"#,
                "",
                r#","sockopt":{"dialerProxy":"b"}"#,
            ),
            forbidden("two next hops"),
        ),
        (
            vless("", "", "").replace(UUID, &"u".repeat(1600)),
            LinkError::TooLong,
        ),
    ]);
}

#[test]
fn the_download_connection_of_xhttp_has_to_be_xhttp_too() {
    let node = |download: &str| {
        let xhttp = format!(r#"{{"extra":{{"downloadSettings":{download}}}}}"#);
        vless(
            "",
            "",
            &format!(r#","network":"xhttp","xhttpSettings":{xhttp}"#),
        )
    };
    let refuses = |error: LinkError, downloads: &[&str]| {
        for download in downloads {
            assert_refused(&[(node(download), error.clone())]);
        }
    };
    refuses(
        unsupported("downloadSettings.network"),
        &[
            r#"{"address":"d.example.com","network":"raw"}"#,
            r#"{"address":"d.example.com","network":"ws"}"#,
            r#"{"address":"d.example.com","network":"xdrive"}"#,
            r#"{"address":"d.example.com","network":["xhttp"]}"#,
            r#"{"address":"d.example.com","network":"ws","method":"xhttp"}"#,
        ],
    );
    refuses(
        unsupported("downloadSettings.method"),
        &[
            r#"{"address":"d.example.com","method":"raw"}"#,
            r#"{"address":"d.example.com","network":"xhttp","method":"masque"}"#,
        ],
    );
    refuses(
        unsupported("downloadSettings.security"),
        &[
            r#"{"address":"d.example.com","network":"xhttp","security":"xtls"}"#,
            r#"{"address":"d.example.com","network":"xhttp","security":"other"}"#,
            r#"{"address":"d.example.com","network":"xhttp","security":true}"#,
        ],
    );
    refuses(
        LinkError::Missing("downloadSettings.network"),
        &[
            "{}",
            r#"{"address":"d.example.com"}"#,
            r#"{"address":"d.example.com","network":null}"#,
        ],
    );
    refuses(
        LinkError::Missing("downloadSettings.address"),
        &[
            r#"{"network":"xhttp"}"#,
            r#"{"network":"xhttp","address":null}"#,
        ],
    );
    for download in [
        r#"{"address":"d.example.com","network":"xhttp"}"#,
        r#"{"address":"d.example.com","network":"splithttp","security":""}"#,
        r#"{"address":"d.example.com","network":"XHTTP","security":"TLS"}"#,
        r#"{"address":"d.example.com","method":"xhttp","security":"none"}"#,
        r#"{"address":"d.example.com","method":"SplitHTTP","security":"tls"}"#,
        r#"{"address":"d.example.com","network":"xhttp","security":"reality"}"#,
        r#"{"address":"d.example.com","network":"xhttp","method":null,"security":null}"#,
        "null",
    ] {
        let parsed = parse(&node(download));
        assert!(parsed.is_ok(), "{download}: {parsed:?}");
    }
}

#[test]
fn refuses_broken_wireguard_hysteria_and_socks_json() {
    assert_refused(&[
        (wireguard("").replace(WG_PRIVATE, "short"), LinkError::Invalid("secretKey")),
        (wireguard("").replace(WG_PUBLIC, "short"), LinkError::Invalid("publicKey")),
        (
            wireguard("").replace("w.example.com:51820", "w.example.com"),
            LinkError::Port,
        ),
        (wireguard(r#","remoteDNS":["dns.google"]"#), LinkError::Invalid("remoteDNS")),
        (
            r#"{"protocol":"hysteria","settings":{"version":1,"address":"h.example.com","port":443},
               "streamSettings":{"network":"hysteria","security":"tls"}}"#
                .into(),
            forbidden("hysteria version"),
        ),
        (
            r#"{"protocol":"socks","settings":{"address":"s.example.com","port":1080},
               "streamSettings":{"security":"tls"}}"#
                .into(),
            unsupported("streamSettings"),
        ),
        (
            r#"{"protocol":"socks","settings":{"servers":[{"address":"a.example.com","port":1},
               {"address":"b.example.com","port":2}]}}"#
                .into(),
            unsupported("socks settings"),
        ),
        (
            r#"{"protocol":"socks","settings":{"address":"s.example.com","port":1080,"user":"u"}}"#
                .into(),
            LinkError::Credentials,
        ),
    ]);
}

#[test]
fn stored_fragments_are_checked_again() {
    let trojan = |tag: &str, extra: &str| {
        format!(
            r#"{{"protocol":"trojan","tag":"{tag}","settings":{{"address":"t.example.com",
               "port":443,"password":"pw"}},"streamSettings":{{"security":"tls"{extra}}}}}"#
        )
    };
    let refused = [
        ("not json".to_owned(), LinkError::Malformed),
        ("{}".to_owned(), LinkError::Missing("outbound")),
        (r#"{"outbounds":[]}"#.to_owned(), LinkError::Missing("outbound")),
        (
            format!(r#"{{"outbounds":[{}]}}"#, trojan("node", "")),
            forbidden("no outbound tagged proxy"),
        ),
        (
            format!(r#"{{"outbounds":[{},{}]}}"#, trojan("proxy", ""), trojan("spare", "")),
            LinkError::Chain(ChainProblem::Unrelated),
        ),
        (
            format!(r#"{{"outbounds":[{},{}]}}"#, trojan("proxy", ""), trojan("proxy", "")),
            LinkError::Chain(ChainProblem::SameTag),
        ),
        (
            r#"{"outbounds":[{"protocol":"socks","tag":"proxy","settings":{"address":"s.example.com","port":1080}}]}"#
                .to_owned(),
            forbidden("socks entry"),
        ),
        (
            format!(r#"{{"outbounds":[{}],"log":{{}}}}"#, trojan("proxy", "")),
            forbidden("log"),
        ),
        (
            format!(r#"{{"outbounds":[{}]}}"#, trojan("proxy", "")).replace("443", "0"),
            LinkError::Port,
        ),
        (
            format!(
                r#"{{"outbounds":[{}]}}"#,
                trojan("proxy", "").replace(r#""settings""#, r#""proxySettings":{"tag":"x"},"settings""#)
            ),
            forbidden("proxySettings"),
        ),
    ];
    for (json, expected) in refused {
        assert_eq!(CoreSpec::from_json(&json), Err(expected), "{json}");
    }
    let chain = format!(
        r#"{{"outbounds":[{},{}]}}"#,
        trojan("proxy", r#","sockopt":{"dialerProxy":"hop"}"#),
        r#"{"protocol":"socks","tag":"hop","settings":{"address":"10.0.0.1","port":1080}}"#
    );
    let spec = CoreSpec::from_json(&chain).unwrap();
    let summary = spec.summary();
    assert_eq!(summary.host.to_string(), "t.example.com");
    assert_eq!(summary.detail.as_deref(), Some("TLS · chained"));
}
