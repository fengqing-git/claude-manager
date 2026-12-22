//! Saved proxies joined into one route: how each kind is sent through the next, how long a route
//! may be, how this computer reaches it, and what is left of it without its exit.

mod samples;
mod support;

use std::num::NonZeroU16;

use cm_model::{Host, ProxyCredentials, ProxyProtocol};
use cm_proxy_link::{CoreSpec, Hop, LinkError, LinkSecret, MAX_SERVERS, Summary, parse};
use samples::{REALITY_KEY, UUID};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use support::forbidden;

/// A saved SOCKS5 server.
struct Server {
    host: Host,
    port: NonZeroU16,
    credentials: Option<ProxyCredentials>,
}

impl Server {
    fn new(host: &str, account: Option<(&str, &str)>) -> Self {
        Self {
            host: Host::parse(host).expect("a host"),
            port: NonZeroU16::new(1080).expect("a port"),
            credentials: account.map(|(username, password)| ProxyCredentials {
                username: username.into(),
                password: password.into(),
            }),
        }
    }

    fn hop(&self) -> Hop<'_> {
        Hop::Socks {
            host: &self.host,
            port: self.port,
            credentials: self.credentials.as_ref(),
        }
    }
}

/// The samples that run in the engine, as they are saved.
fn nodes() -> impl Iterator<Item = (&'static str, CoreSpec)> {
    samples::all().into_iter().filter_map(|sample| {
        match parse(&sample.input).expect("a valid sample").secret {
            LinkSecret::Core(spec) => Some((sample.case, spec)),
            LinkSecret::Socks(_) => None,
        }
    })
}

fn node(case: &str) -> CoreSpec {
    let found = nodes().find(|(name, _)| *name == case);
    found.unwrap_or_else(|| panic!("no sample is {case}")).1
}

fn stored(outbounds: &Value) -> CoreSpec {
    CoreSpec::from_json(&json!({ "outbounds": outbounds }).to_string())
        .unwrap_or_else(|error| panic!("{outbounds}: {error}"))
}

/// A node with a front of its own, saved before its downloads went through that one too.
fn saved_before() -> CoreSpec {
    let mut fragment = node("vless downloading from another server, both through a front").value();
    let sockopt = &mut fragment["outbounds"][0]["streamSettings"]["sockopt"];
    let sockopt = sockopt.as_object_mut().expect("socket settings");
    assert!(sockopt.remove("penetrate").is_some());
    stored(&fragment["outbounds"])
}

/// The outbounds of `route`, each of which goes through the next.
fn outbounds(route: &CoreSpec) -> Vec<Value> {
    let outbounds = route.value()["outbounds"]
        .as_array()
        .expect("a list")
        .clone();
    let tags: Vec<&Value> = outbounds.iter().map(|outbound| &outbound["tag"]).collect();
    assert_eq!(*tags[0], "proxy");
    for (position, outbound) in outbounds.iter().enumerate() {
        let next = outbound.pointer("/streamSettings/sockopt/dialerProxy");
        assert_eq!(next, tags.get(position + 1).copied(), "{tags:?}");
    }
    outbounds
}

/// A proxy without a front runs as it always has, down to the bytes a running engine is found
/// again by.
#[test]
fn a_node_on_its_own_stays_as_it_is_stored() {
    for (case, node) in nodes().chain([("saved before", saved_before())]) {
        let route = CoreSpec::join(&[Hop::Node(&node)]).unwrap();
        assert_eq!(route.as_json(), node.as_json(), "{case}");
        assert_eq!(route, node, "{case}");
    }
}

#[test]
fn a_socks5_server_on_its_own_is_no_route() {
    let server = Server::new("203.0.113.10", None);
    let alone = CoreSpec::join(&[server.hop()]);
    assert_eq!(alone, Err(forbidden("socks entry")));
    assert_eq!(CoreSpec::join(&[]), Err(LinkError::Missing("outbound")));
}

#[test]
fn a_route_is_what_its_servers_are_when_pasted_together() {
    let exit = Server::new("203.0.113.10", Some(("alice", "s3cr:t")));
    let shadowsocks = stored(&json!([{
        "protocol": "shadowsocks", "tag": "proxy",
        "settings": {
            "address": "ss.example.com", "port": 8388,
            "method": "aes-128-gcm", "password": "ss-pass",
        },
    }]));
    let vless = stored(&json!([{
        "protocol": "vless", "tag": "proxy",
        "settings": { "vnext": [{
            "address": "exit.example.com", "port": 443,
            "users": [{ "id": UUID, "encryption": "none" }],
        }] },
        "streamSettings": { "network": "raw", "security": "tls" },
    }]));
    let front = Server::new("198.51.100.40", None);
    for (hops, case) in [
        (
            [exit.hop(), Hop::Node(&shadowsocks)],
            "socks5 through shadowsocks",
        ),
        (
            [Hop::Node(&vless), front.hop()],
            "vless in the vnext form through a socks hop, the old proxySettings way",
        ),
    ] {
        let (route, pasted) = (CoreSpec::join(&hops).unwrap(), node(case));
        assert_eq!(route.value(), pasted.value(), "{case}");
        assert_eq!(route, pasted, "{case}");
    }
}

#[test]
fn every_node_can_be_gone_through() {
    let exit = Server::new("203.0.113.10", Some(("alice", "s3cr:t")));
    for (case, front) in nodes() {
        let route = CoreSpec::join(&[exit.hop(), Hop::Node(&front)])
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(outbounds(&route).len(), route.server_count(), "{case}");
        assert_eq!(route.server_count(), front.server_count() + 1, "{case}");
        let summary = Summary {
            protocol: ProxyProtocol::Socks5,
            host: exit.host.clone(),
            port: exit.port,
            detail: Some("chained".into()),
            is_insecure: false,
        };
        assert_eq!(route.summary(), &summary, "{case}");
        // What is stored of such a route, as a copy of the proxy, is read back as it is.
        assert!(route.fits_storage(), "{case}");
        let reread = CoreSpec::from_json(route.as_json());
        assert_eq!(reread, Ok(route), "{case}");
    }
}

#[test]
fn every_node_reached_over_tcp_can_go_through_another() {
    let front = Server::new("fd00::7", None);
    for (case, exit) in nodes().filter(|(_, node)| !node.is_dialed_over_udp()) {
        let route = CoreSpec::join(&[Hop::Node(&exit), front.hop()])
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        let last = json!({
            "protocol": "socks", "tag": format!("proxy-{}", exit.server_count()),
            "settings": { "address": "fd00::7", "port": 1080 },
        });
        assert_eq!(outbounds(&route).last(), Some(&last), "{case}");
        let own = exit.summary().clone();
        let detail = match own.detail.as_deref() {
            Some(detail) if detail.ends_with("chained") => detail.to_owned(),
            Some(detail) => format!("{detail} · chained"),
            None => "chained".to_owned(),
        };
        let summary = Summary {
            detail: Some(detail),
            ..own
        };
        assert_eq!(route.summary(), &summary, "{case}");
        assert_eq!(CoreSpec::from_json(route.as_json()), Ok(route), "{case}");
    }
}

/// One in the middle brings a front node of its own, which stays next to it.
#[test]
fn a_route_keeps_the_order_of_its_proxies() {
    let exit = Server::new("203.0.113.10", None);
    let pasted = node("trojan dialing through shadowsocks");
    let middle = Server::new("198.51.100.4", None);
    let first = node("vless reality vision");
    let hops = [
        exit.hop(),
        Hop::Node(&pasted),
        middle.hop(),
        Hop::Node(&first),
    ];
    let route = CoreSpec::join(&hops).unwrap();
    let tags: Vec<Value> = outbounds(&route)
        .into_iter()
        .map(|mut outbound| outbound["tag"].take())
        .collect();
    assert_eq!(
        tags,
        ["proxy", "proxy-1", "proxy-2", "proxy-3", "proxy-4"].map(Value::from)
    );
    let hosts: Vec<String> = (0..route.server_count())
        .map(|skipped| route.without_exits(skipped).unwrap())
        .map(|rest| rest.summary().host.to_string())
        .collect();
    assert_eq!(
        hosts,
        [
            "203.0.113.10",
            "t.example.com",
            "ss.example.com",
            "198.51.100.4",
            "reality.example.com",
        ]
    );
}

/// XHTTP opens its downloads on its own, and straight from this computer unless told otherwise.
#[test]
fn downloads_go_through_the_fronts_too() {
    let server = Server::new("203.0.113.10", None);
    let split = node("vless xhttp with a download connection of its own");
    let old = saved_before();
    for (hops, expected) in [
        (vec![Hop::Node(&split), server.hop()], vec![true, false]),
        (
            vec![server.hop(), Hop::Node(&split), server.hop()],
            vec![false, true, false],
        ),
        // This computer connects to it.
        (vec![server.hop(), Hop::Node(&split)], vec![false, false]),
        // Those of a node that still opened them itself.
        (
            vec![Hop::Node(&old), server.hop()],
            vec![true, false, false],
        ),
        (
            vec![server.hop(), Hop::Node(&old)],
            vec![false, true, false],
        ),
    ] {
        let route = CoreSpec::join(&hops).unwrap();
        let penetrates: Vec<bool> = outbounds(&route)
            .iter()
            .map(|outbound| outbound.pointer("/streamSettings/sockopt/penetrate"))
            .map(|penetrate| penetrate == Some(&json!(true)))
            .collect();
        assert_eq!(penetrates, expected, "{hops:?}");
    }
}

/// What is stored of a node from before stays as it is; only what Xray is given goes through
/// the front as a whole. Any other node runs as it is stored, to the byte.
#[test]
fn downloads_of_a_node_saved_before_go_through_its_own_front_too() {
    for (case, node) in nodes() {
        assert_eq!(node.engine_json().as_str(), node.as_json(), "{case}");
    }
    let old = saved_before();
    assert!(!old.as_json().contains("penetrate"));
    let mut expected = old.value();
    expected["outbounds"][0]["streamSettings"]["sockopt"]["penetrate"] = json!(true);
    let run: Value = serde_json::from_str(&old.engine_json()).unwrap();
    assert_eq!(run, expected);
}

#[test]
fn a_route_goes_through_eight_servers_at_most() {
    let server = Server::new("203.0.113.10", None);
    let mut hops = vec![server.hop(); MAX_SERVERS];
    let longest = CoreSpec::join(&hops).unwrap();
    assert_eq!(longest.server_count(), MAX_SERVERS);
    // The front node that came with one of them counts too.
    let pair = node("trojan dialing through shadowsocks");
    hops[1] = Hop::Node(&pair);
    assert_eq!(CoreSpec::join(&hops), Err(LinkError::TooManyServers));

    // So it is for what is pasted or stored as one.
    let mut list = outbounds(&longest);
    list[MAX_SERVERS - 1]["streamSettings"] = json!({ "sockopt": { "dialerProxy": "last" } });
    list.push(json!({
        "protocol": "socks", "tag": "last",
        "settings": { "address": "198.51.100.40", "port": 1080 },
    }));
    let fragment = json!({ "outbounds": list }).to_string();
    let refused = parse(&fragment).unwrap_err();
    assert_eq!(refused, LinkError::TooManyServers);
    assert_eq!(CoreSpec::from_json(&fragment), Err(refused.clone()));
    let text = forbidden("too many outbounds").to_string();
    assert_eq!(refused.to_string(), text);
    assert_eq!(refused.forbidden_setting(), None);
}

/// Each proxy on it was small enough to be stored. The route is only run.
#[test]
fn a_route_may_be_larger_than_what_is_stored() {
    let exit = Server::new("203.0.113.10", Some(("alice", "s3cr:t")));
    let front = node("vless reality vision");
    let mut hops = vec![exit.hop()];
    hops.extend([Hop::Node(&front); 3]);
    let route = CoreSpec::join(&hops).unwrap();
    assert!(route.fits_storage());
    assert_eq!(CoreSpec::from_json(route.as_json()), Ok(route));

    hops.push(Hop::Node(&front));
    let route = CoreSpec::join(&hops).unwrap();
    assert!(!route.fits_storage());
    assert_eq!(route.server_count(), 5);
    let reread = CoreSpec::from_json(route.as_json());
    assert_eq!(reread, Err(LinkError::TooLong));
}

/// With an empty name the engine would connect without an account.
#[test]
fn an_account_that_would_not_be_used_is_refused() {
    let front = node("vless reality vision");
    let open = Server::new("203.0.113.10", None);
    let long = "x".repeat(256);
    let long = long.as_str();
    for account in [("", "p"), ("u", ""), (long, "p"), ("u", long)] {
        let server = Server::new("203.0.113.11", Some(account));
        for hops in [
            vec![server.hop(), Hop::Node(&front)],
            vec![open.hop(), server.hop(), Hop::Node(&front)],
            vec![open.hop(), server.hop()],
        ] {
            let route = CoreSpec::join(&hops);
            assert_eq!(route, Err(LinkError::Credentials), "{account:?}");
        }
    }
}

#[test]
fn the_front_nodes_are_left_without_the_exits() {
    let exit = Server::new("203.0.113.10", Some(("alice", "s3cr:t")));
    let second = Server::new("203.0.113.11", Some(("bob", "s3cr:t")));
    for (case, front) in nodes() {
        let hops = [exit.hop(), second.hop(), Hop::Node(&front)];
        let route = CoreSpec::join(&hops).unwrap();
        let count = route.server_count();
        for skipped in 0..count {
            let rest = route.without_exits(skipped).unwrap();
            let mut expected = outbounds(&route).split_off(skipped);
            expected[0]["tag"] = json!("proxy");
            assert_eq!(outbounds(&rest), expected, "{case}, {skipped} skipped");
            assert_eq!(rest.is_dialed_over_udp(), route.is_dialed_over_udp());
        }
        assert_eq!(route.without_exits(0).as_ref(), Some(&route), "{case}");
        if front.server_count() == 1 {
            // As it is saved: the way it runs on its own.
            assert_eq!(route.without_exits(2), Some(front), "{case}");
        }
        assert_eq!(route.without_exits(count), None, "{case}");
        assert_eq!(route.without_exits(usize::MAX), None, "{case}");
    }
}

/// On its own a SOCKS5 server needs no engine, but the engine takes it.
#[test]
fn a_socks5_server_may_be_all_that_is_left() {
    let exit = node("trojan saying not to skip verification");
    let front = Server::new("203.0.113.10", Some(("alice", "s3cr:t")));
    let route = CoreSpec::join(&[Hop::Node(&exit), front.hop()]).unwrap();
    let rest = route.without_exits(1).unwrap();
    let left = json!({ "outbounds": [{
        "protocol": "socks", "tag": "proxy",
        "settings": { "address": "203.0.113.10", "port": 1080, "user": "alice", "pass": "s3cr:t" },
    }] });
    assert_eq!(rest.value(), left);
    assert_eq!(rest.summary().host, front.host);
    assert_eq!(rest.summary().detail, None);
    let reread = CoreSpec::from_json(rest.as_json());
    assert_eq!(reread, Err(forbidden("socks entry")), "it is not stored");
}

/// By the server this computer connects to, which is the last.
#[test]
fn a_node_reached_over_udp_is_told_apart() {
    const OTHERS_OVER_UDP: [&str; 3] = [
        "vmess mkcp with seed and header",
        "socks5 through hysteria2, which goes over udp",
        "socks5 through wireguard",
    ];
    let mut seen = 0;
    for (case, node) in nodes() {
        let is_other = OTHERS_OVER_UDP.contains(&case);
        let is_over_udp = is_other
            || matches!(
                node.summary().protocol,
                ProxyProtocol::Hysteria2 | ProxyProtocol::Wireguard
            );
        assert_eq!(node.is_dialed_over_udp(), is_over_udp, "{case}");
        seen += usize::from(is_other);
    }
    assert_eq!(seen, OTHERS_OVER_UDP.len());
}

#[test]
fn transports_that_run_over_udp_are_told_apart() {
    let is_over_udp = |stream: &Value| {
        let node = stored(&json!([{
            "protocol": "vmess", "tag": "proxy",
            "settings": { "address": "v.example.com", "port": 443, "id": UUID },
            "streamSettings": stream,
        }]));
        node.is_dialed_over_udp()
    };
    let xhttp = |security: &str, alpn: Value| json!({ "network": "xhttp", "security": security, "tlsSettings": { "alpn": alpn } });
    for (stream, expected) in [
        (json!({}), false),
        (json!({ "network": "KCP" }), true),
        (json!({ "network": "mkcp", "security": "tls" }), true),
        (json!({ "network": "hysteria" }), true),
        (json!({ "network": "xhttp" }), false),
        (json!({ "network": "xhttp", "security": "tls" }), false),
        (xhttp("tls", json!(["h3"])), true),
        (xhttp("tls", json!("h3")), true),
        (xhttp("tls", json!(["h2"])), false),
        (xhttp("tls", json!([])), false),
        // With a choice it takes HTTP/2, and HTTP/1.1 without TLS.
        (xhttp("tls", json!(["h3", "h2"])), false),
        (xhttp("tls", json!("h3,h2")), false),
        (xhttp("none", json!(["h3"])), false),
        (xhttp("reality", json!(["h3"])), false),
        (
            json!({
                "network": "SplitHTTP", "security": "tls", "tlsSettings": { "alpn": ["h3"] },
            }),
            true,
        ),
        (
            json!({ "network": "ws", "security": "tls", "tlsSettings": { "alpn": ["h3"] } }),
            false,
        ),
    ] {
        assert_eq!(is_over_udp(&stream), expected, "{stream}");
    }
    // Its downloads may, where it does not.
    for transport in ["xhttpSettings", "splithttpSettings"] {
        for (alpn, expected) in [("h3", true), ("h2", false)] {
            let settings = json!({ "downloadSettings": {
                "address": "down.example.com", "port": 443, "network": "xhttp",
                "security": "TLS", "tlsSettings": { "alpn": [alpn] },
            } });
            for settings in [settings.clone(), json!({ "extra": settings })] {
                let stream = json!({
                    "network": "xhttp", "security": "tls", transport: settings,
                });
                assert_eq!(is_over_udp(&stream), expected, "{stream}");
            }
        }
    }
}

#[test]
fn a_plain_socks5_exit_is_what_was_saved() {
    let front = node("vless reality vision");
    for (host, account) in [
        ("203.0.113.10", Some(("alice", "s3cr:t"))),
        ("2001:db8::10", None),
        ("exit.example.com", Some(("bob", "p\"ä ss"))),
    ] {
        let saved = Server::new(host, account);
        let route = CoreSpec::join(&[saved.hop(), Hop::Node(&front)]).unwrap();
        let exit = route.socks_exit().unwrap();
        assert_eq!((exit.host, exit.port), (saved.host, saved.port));
        let credentials = exit.credentials.as_ref().map(|credentials| {
            (
                credentials.username.as_str(),
                credentials.password.expose_secret(),
            )
        });
        assert_eq!(credentials, account, "{host}");
    }
}

#[test]
fn only_a_plain_socks5_exit_can_be_logged_in_to() {
    let mut seen = 0;
    for (case, node) in nodes() {
        let exit = node.socks_exit();
        let is_plain = node.summary().protocol == ProxyProtocol::Socks5
            && node.summary().detail.as_deref() == Some("chained");
        assert_eq!(exit.is_some(), is_plain, "{case}");
        seen += usize::from(is_plain);
    }
    assert!(seen > 1);
    let listed = node("socks5 in the servers form through a trojan node still tagged proxy");
    let exit = listed.socks_exit().unwrap();
    assert_eq!(exit.host.to_string(), "exit.example.com");
    assert_eq!(exit.credentials.unwrap().username, "bob");

    let is_plain = |stream: &Value| {
        let mut stream = stream.clone();
        stream["sockopt"] = json!({ "dialerProxy": "proxy-1" });
        let node = stored(&json!([
            {
                "protocol": "socks", "tag": "proxy", "streamSettings": stream,
                "settings": { "address": "s.example.com", "port": 1080 },
            },
            {
                "protocol": "http", "tag": "proxy-1",
                "settings": { "address": "f.example.com", "port": 3128 },
            },
        ]));
        node.socks_exit().is_some()
    };
    for stream in [
        json!({}),
        json!({ "network": "TCP", "security": "" }),
        json!({ "network": "raw", "security": "none", "tlsSettings": { "alpn": ["h2"] } }),
        json!({ "rawSettings": { "header": { "type": "none" } } }),
    ] {
        assert!(is_plain(&stream), "{stream}");
    }
    for stream in [
        json!({ "security": "tls" }),
        json!({ "security": "reality" }),
        json!({ "network": "WS" }),
        json!({ "network": "xhttp" }),
        json!({ "rawSettings": { "header": { "type": "http" } } }),
        json!({ "network": "tcp", "tcpSettings": { "header": { "type": "HTTP" } } }),
        json!({ "finalmask": { "tcp": [{ "type": "sudoku" }] } }),
    ] {
        assert!(!is_plain(&stream), "{stream}");
    }
}

#[test]
fn debug_output_of_a_route_shows_no_secrets() {
    let exit = Server::new("203.0.113.10", Some(("alice", "s3cr:t")));
    let front = node("vless reality vision");
    let hops = [exit.hop(), Hop::Node(&front)];
    let route = CoreSpec::join(&hops).unwrap();
    let rest = route.without_exits(1);
    let debug = format!("{hops:?} {route:?} {rest:?} {:?}", route.socks_exit());
    assert!(debug.contains("203.0.113.10"), "{debug}");
    for secret in ["s3cr:t", UUID, REALITY_KEY] {
        assert!(!debug.contains(secret), "{debug}");
    }
}
