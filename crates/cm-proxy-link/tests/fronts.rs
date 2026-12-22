//! Pasted JSON where one node goes through another: which chains are taken, what a SOCKS5
//! server has to look like in one, and that nothing goes around the front node.

mod samples;
mod support;

use cm_proxy_link::{ChainProblem, CoreSpec, LinkError, LinkSecret, parse};
use samples::UUID;
use serde_json::{Value, json};
use support::{assert_refused, unsupported};

/// `settings` as a SOCKS5 server that goes through the outbound tagged `next`.
fn socks_exit(settings: &Value, next: &str) -> Value {
    json!({
        "protocol": "socks", "tag": "proxy", "settings": settings,
        "streamSettings": { "sockopt": { "dialerProxy": next } },
    })
}

fn front(tag: &str) -> Value {
    json!({
        "protocol": "shadowsocks", "tag": tag,
        "settings": {
            "address": "f.example.com", "port": 8388, "method": "aes-128-gcm", "password": "p",
        },
    })
}

#[test]
fn a_socks5_server_goes_through_the_nodes_pasted_with_it() {
    let server = json!({ "address": "s.example.com", "port": 1080, "user": "u", "pass": "p" });
    let exit = socks_exit(&server, "front");
    let mut loops = front("front");
    loops["streamSettings"] = json!({ "sockopt": { "dialerProxy": "proxy" } });
    let cases = [
        (json!([exit]), ChainProblem::MissingFront),
        (json!([exit, front("other")]), ChainProblem::MissingFront),
        (json!([exit, front("proxy")]), ChainProblem::SameTag),
        (
            json!([exit, front("front"), front("front")]),
            ChainProblem::SameTag,
        ),
        (
            json!([exit, front("front"), front("spare")]),
            ChainProblem::Unrelated,
        ),
        (json!([exit, loops]), ChainProblem::Loop),
        (json!([socks_exit(&server, "proxy")]), ChainProblem::Loop),
    ];
    for (outbounds, problem) in cases {
        let fragment = json!({ "outbounds": outbounds }).to_string();
        assert_refused(&[(fragment.clone(), LinkError::Chain(problem))]);
        assert_eq!(
            CoreSpec::from_json(&fragment),
            Err(LinkError::Chain(problem)),
            "{fragment}"
        );
    }
    // The older way to name the next hop is the same.
    let older = json!({
        "protocol": "socks", "settings": server, "proxySettings": { "tag": "front" },
    });
    let missing = LinkError::Chain(ChainProblem::MissingFront);
    assert_refused(&[(older.to_string(), missing)]);
}

#[test]
fn a_socks5_server_behind_a_front_node_is_one_with_one_account() {
    let user = json!({ "user": "u", "pass": "p" });
    let server = json!({ "address": "s.example.com", "port": 1080, "users": [user] });
    let flat = |more: Value| {
        let mut settings = json!({ "address": "s.example.com", "port": 1080 });
        for (name, value) in more.as_object().unwrap() {
            settings[name] = value.clone();
        }
        settings
    };
    let listed = |users: Value| json!({ "servers": [{ "address": "s.example.com", "port": 1080, "users": users }] });
    let fragment = |settings: &Value| {
        json!({ "outbounds": [socks_exit(settings, "front"), front("front")] }).to_string()
    };
    for settings in [
        flat(json!({})),
        flat(json!({ "user": "u", "pass": "p", "level": 0, "email": "e" })),
        flat(json!({ "user": "", "pass": "" })),
        flat(json!({ "user": "u", "pass": "p", "users": [user] })),
        flat(json!({ "user": null, "pass": null, "users": [], "servers": null })),
        listed(json!([])),
        listed(json!([user])),
        json!({ "servers": [server] }),
        json!({ "servers": [{ "address": "s.example.com", "port": 1080 }] }),
    ] {
        let parsed = parse(&fragment(&settings));
        assert!(parsed.is_ok(), "{settings}: {parsed:?}");
    }
    let refused = [
        (
            json!({ "servers": [server, server] }),
            LinkError::SocksServers,
        ),
        (listed(json!([user, user])), LinkError::SocksServers),
        (
            flat(json!({ "users": [user, user] })),
            LinkError::SocksServers,
        ),
        (flat(json!({ "user": "u" })), LinkError::Credentials),
        (
            flat(json!({ "user": "u", "pass": "" })),
            LinkError::Credentials,
        ),
        (
            flat(json!({ "user": "", "pass": "p" })),
            LinkError::Credentials,
        ),
        (
            flat(json!({ "user": "u", "pass": 1234 })),
            LinkError::Credentials,
        ),
        (
            flat(json!({ "user": "u", "pass": "p".repeat(256) })),
            LinkError::Credentials,
        ),
        // Xray reads none of these and would connect without an account.
        (
            flat(json!({ "username": "u", "password": "p" })),
            LinkError::Credentials,
        ),
        (flat(json!({ "username": "u" })), LinkError::Credentials),
        (flat(json!({ "users": [user] })), LinkError::Credentials),
        (flat(json!({ "accounts": [user] })), LinkError::Credentials),
        (
            listed(json!([{ "username": "u", "password": "p" }])),
            LinkError::Credentials,
        ),
        (listed(json!([{}])), LinkError::Credentials),
        (listed(json!([null])), LinkError::Credentials),
        (listed(user.clone()), LinkError::Credentials),
        (
            json!({ "servers": [{
                "address": "s.example.com", "port": 1080, "user": "u", "pass": "p",
            }] }),
            LinkError::Credentials,
        ),
        (
            json!({
                "servers": [{ "address": "s.example.com", "port": 1080 }], "user": "u", "pass": "p",
            }),
            LinkError::Credentials,
        ),
    ];
    for (settings, error) in refused {
        let fragment = fragment(&settings);
        assert_refused(&[(fragment.clone(), error.clone())]);
        assert_eq!(
            CoreSpec::from_json(&fragment),
            Err(error.clone()),
            "{settings}"
        );
        // A front node is held to the same when it is pasted; one saved before is left alone.
        let front = json!({ "protocol": "socks", "tag": "front", "settings": settings });
        let behind_it = json!({ "outbounds": [trojan("proxy", Some("front")), front] }).to_string();
        assert_refused(&[(behind_it.clone(), error)]);
        assert!(CoreSpec::from_json(&behind_it).is_ok(), "{settings}");
    }
}

/// A Trojan node over TLS, through the outbound tagged `next` if there is one.
fn trojan(tag: &str, next: Option<&str>) -> Value {
    let mut node = json!({
        "protocol": "trojan", "tag": tag,
        "settings": { "address": "t.example.com", "port": 443, "password": "p" },
        "streamSettings": { "security": "tls" },
    });
    if let Some(next) = next {
        node["streamSettings"]["sockopt"] = json!({ "dialerProxy": next });
    }
    node
}

/// The outbounds that `list` is saved as.
fn saved(list: &Value) -> Vec<Value> {
    let input = json!({ "outbounds": list }).to_string();
    let parsed = parse(&input).unwrap_or_else(|error| panic!("{input}: {error}"));
    let LinkSecret::Core(spec) = parsed.secret else {
        panic!("{input} needs no engine");
    };
    spec.value()["outbounds"]
        .as_array()
        .expect("a list")
        .clone()
}

/// A VLESS node that downloads from another server, with those settings at `place`.
fn split_node(tag: &str, place: &str, sockopt: &Value) -> Value {
    let mut settings = json!({
        "address": "down.example.com", "port": 443, "network": "xhttp", "security": "tls",
    });
    let mut names: Vec<&str> = place.split('.').collect();
    let transport = names.remove(0);
    for name in names.into_iter().rev() {
        settings = json!({ name: settings });
    }
    json!({
        "protocol": "vless", "tag": tag,
        "settings": {
            "address": "up.example.com", "port": 443, "id": UUID, "encryption": "none",
        },
        "streamSettings": {
            "network": "xhttp", "security": "tls", transport: settings, "sockopt": sockopt,
        },
    })
}

#[test]
fn a_download_connection_goes_through_the_front_node_too() {
    let penetrate = |outbound: &Value| {
        outbound
            .pointer("/streamSettings/sockopt/penetrate")
            .cloned()
    };
    for place in [
        "xhttpSettings.downloadSettings",
        "xhttpSettings.extra.downloadSettings",
        "splithttpSettings.downloadSettings",
        "splithttpSettings.extra.downloadSettings",
    ] {
        let through = json!({ "dialerProxy": "front" });
        for sockopt in [
            through.clone(),
            json!({ "dialerProxy": "front", "penetrate": false }),
        ] {
            let exit = split_node("exit", place, &sockopt);
            let outbounds = saved(&json!([exit, front("front")]));
            assert_eq!(penetrate(&outbounds[0]), Some(json!(true)), "{place}");
            assert_eq!(penetrate(&outbounds[1]), None, "{place}");
        }
        // In the middle of a longer chain, behind a SOCKS5 exit.
        let server = json!({ "address": "s.example.com", "port": 1080 });
        let middle = split_node("middle", place, &through);
        let outbounds = saved(&json!([
            socks_exit(&server, "middle"),
            middle,
            front("front")
        ]));
        assert_eq!(penetrate(&outbounds[0]), None, "{place}");
        assert_eq!(penetrate(&outbounds[1]), Some(json!(true)), "{place}");
        // As the first node, which this computer connects to, nothing is added.
        let first = split_node("front", place, &json!({}));
        let outbounds = saved(&json!([socks_exit(&server, "front"), first]));
        assert_eq!(penetrate(&outbounds[1]), None, "{place}");
        // A node saved before stays as it is.
        let old = split_node("proxy", place, &json!({ "dialerProxy": "proxy-1" }));
        let old = json!({ "outbounds": [old, front("proxy-1")] });
        let spec = CoreSpec::from_json(&old.to_string()).unwrap();
        assert_eq!(spec.value(), old);
    }
}

#[test]
fn socks5_servers_get_no_shared_connections() {
    let mux = json!({ "enabled": true, "concurrency": 8 });
    let server = json!({ "address": "s.example.com", "port": 1080 });
    let with_mux = |mut outbound: Value| {
        outbound["mux"] = mux.clone();
        outbound
    };
    let outbounds = saved(&json!([
        with_mux(socks_exit(&server, "front")),
        with_mux(front("front")),
    ]));
    assert_eq!(outbounds[0].get("mux"), None);
    assert_eq!(outbounds[1]["mux"], mux, "the engine's own servers can");

    let front = json!({ "protocol": "socks", "tag": "front", "settings": server });
    let outbounds = saved(&json!([
        with_mux(trojan("exit", Some("front"))),
        with_mux(front),
    ]));
    assert_eq!(outbounds[0]["mux"], mux);
    assert_eq!(outbounds[1].get("mux"), None);
}

#[test]
fn a_node_that_skips_verification_is_refused_when_pasted() {
    let server = json!({ "address": "s.example.com", "port": 1080 });
    let insecure = json!({ "allowInsecure": true });
    let chain = |front: &Value| json!({ "outbounds": [socks_exit(&server, "front"), front] });

    let mut node = trojan("front", None);
    node["streamSettings"]["tlsSettings"] = insecure.clone();
    assert_refused(&[
        (node.to_string(), unsupported("allowInsecure")),
        (chain(&node).to_string(), unsupported("allowInsecure")),
    ]);
    node["tag"] = json!("proxy");
    let old = json!({ "outbounds": [node] });
    assert!(CoreSpec::from_json(&old.to_string()).is_ok());

    let mut downloads = split_node("front", "xhttpSettings.downloadSettings", &json!({}));
    let download = "/streamSettings/xhttpSettings/downloadSettings";
    downloads.pointer_mut(download).unwrap()["tlsSettings"] = insecure.clone();
    assert_refused(&[(chain(&downloads).to_string(), unsupported("allowInsecure"))]);

    // Where the engine does not read it, or it says no, it does not matter.
    let mut verified = trojan("front", None);
    verified["streamSettings"]["tlsSettings"] = json!({ "allowInsecure": false });
    let mut plain = front("front");
    plain["streamSettings"] = json!({ "security": "none", "tlsSettings": insecure });
    for node in [verified, plain] {
        let parsed = parse(&chain(&node).to_string());
        assert!(parsed.is_ok(), "{node}: {parsed:?}");
    }
}
