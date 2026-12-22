//! Xray-core itself accepts every fragment the parser produces.
//!
//! Runs only when `CM_PROXY_CORE` names an Xray-core binary (v26.11.9 or later):
//! `CM_PROXY_CORE=/path/to/xray cargo test -p cm-proxy-link --test xray_check`.
//! Each sample becomes the config the daemon runs (a password-protected SOCKS inbound on
//! loopback, the fragment, whose first outbound takes all traffic) and goes through
//! `xray run -test -c stdin:`, which builds every outbound without contacting anything.

mod samples;
mod support;

use std::io::Write as _;
use std::num::NonZeroU16;
use std::process::{Command, Stdio};

use cm_model::{Host, ProxyCredentials};
use cm_proxy_link::{CoreSpec, Hop, LinkSecret, parse};
use serde_json::{Value, json};
use support::{SERVER_LISTS, outbound_with, server};

fn full_config(spec: &CoreSpec) -> Value {
    json!({
        "log": { "loglevel": "none" },
        "inbounds": [{
            "tag": "gw-in", "listen": "127.0.0.1", "port": 21080, "protocol": "socks",
            "settings": {
                "auth": "password", "udp": true,
                "accounts": [{ "user": "gw", "pass": "per-launch-secret" }],
            },
        }],
        "outbounds": spec.value()["outbounds"].clone(),
    })
}

#[allow(
    clippy::disallowed_methods,
    reason = "a test running the engine's config check, not the daemon"
)]
fn check(binary: &std::ffi::OsStr, config: &Value) -> Result<(), String> {
    let mut child = Command::new(binary)
        .args(["run", "-test", "-c", "stdin:"])
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| error.to_string())?;
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    stdin
        .write_all(config.to_string().as_bytes())
        .map_err(|error| error.to_string())?;
    drop(stdin);
    let output = child
        .wait_with_output()
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&output.stderr));
        Err(text)
    }
}

#[test]
fn xray_accepts_every_generated_fragment() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        eprintln!("CM_PROXY_CORE is not set: skipping the Xray check");
        return;
    };
    let mut checked = 0;
    let mut failures = Vec::new();
    for sample in samples::all() {
        let parsed =
            parse(&sample.input).unwrap_or_else(|error| panic!("{}: {error}", sample.case));
        let LinkSecret::Core(spec) = parsed.secret else {
            continue;
        };
        checked += 1;
        if let Err(error) = check(&binary, &full_config(&spec)) {
            let reason = error.lines().last().unwrap_or_default().to_owned();
            failures.push(format!("{}: {reason}", sample.case));
        }
    }
    assert!(
        failures.is_empty(),
        "Xray refused:\n{}",
        failures.join("\n")
    );
    eprintln!("Xray accepted {checked} fragments");
    assert!(checked >= 30, "only {checked} fragments checked");
}

/// Each node between two SOCKS5 servers, and what is left of such a route without its exits.
#[test]
fn xray_accepts_every_joined_route() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let exit_host = Host::parse("203.0.113.10").unwrap();
    let first_host = Host::parse("2001:db8::10").unwrap();
    let port = NonZeroU16::new(1080).unwrap();
    let credentials = ProxyCredentials {
        username: "alice".into(),
        password: "s3cr:t".into(),
    };
    let exit = Hop::Socks {
        host: &exit_host,
        port,
        credentials: Some(&credentials),
    };
    let first = Hop::Socks {
        host: &first_host,
        port,
        credentials: None,
    };
    let mut checked = 0;
    let mut failures = Vec::new();
    for sample in samples::all() {
        let LinkSecret::Core(node) = parse(&sample.input).unwrap().secret else {
            continue;
        };
        let mut hops = vec![exit, Hop::Node(&node)];
        // What is reached over UDP goes through no other.
        if !node.is_dialed_over_udp() {
            hops.push(first);
        }
        let route =
            CoreSpec::join(&hops).unwrap_or_else(|error| panic!("{}: {error}", sample.case));
        for skipped in 0..route.server_count() {
            let part = route.without_exits(skipped).unwrap();
            checked += 1;
            if let Err(error) = check(&binary, &full_config(&part)) {
                let reason = error.lines().last().unwrap_or_default();
                failures.push(format!("{} without {skipped}: {reason}", sample.case));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "Xray refused:\n{}",
        failures.join("\n")
    );
    eprintln!("Xray accepted {checked} parts of joined routes");
    assert!(checked >= 60, "only {checked} parts checked");
}

/// The rule setting names are read by here has to be the engine's own.
#[test]
fn xray_reads_a_name_in_every_spelling() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let is_read = |name: &str| {
        let mut stream = json!({ "security": "tls" });
        stream[name] = json!({ "dialerProxy": ["not a tag"] });
        let config = json!({
            "outbounds": [{
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "v.example.com", "port": 443, "id": samples::UUID,
                    "encryption": "none",
                },
                "streamSettings": stream,
            }],
        });
        check(&binary, &config).is_err()
    };
    for name in ["sockopt", "SOCKOPT", "SockOpt", "\u{17f}oc\u{212a}opt"] {
        assert!(is_read(name), "{name}");
    }
    for name in ["sock_opt", "sock-opt", "sockopts"] {
        assert!(!is_read(name), "{name}");
    }
}

/// The server described here has to be the one the engine takes. It refuses a list of two
/// servers where it reads one, and ignores it elsewhere.
#[test]
fn xray_takes_the_server_from_the_same_place() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let refused = json!([{}, {}]);
    for (protocol, own, other) in SERVER_LISTS {
        let servers = json!([server("n.example.com")]);
        let mut flat = server("n.example.com");
        flat[own] = refused.clone();
        flat[other] = refused.clone();
        for (settings, is_taken) in [
            (flat, true),
            (json!({ own: servers, other: refused }), true),
            (json!({ own: refused, other: servers }), false),
            (json!({ other: servers }), false),
        ] {
            let outbound = outbound_with(protocol, &settings);
            assert_eq!(parse(&outbound.to_string()).is_ok(), is_taken, "{outbound}");
            let checked = check(&binary, &json!({ "outbounds": [outbound] }));
            assert_eq!(checked.is_ok(), is_taken, "{settings}: {checked:?}");
        }
    }
}

/// What is refused of a SOCKS5 server behind a front node is what the engine refuses too.
#[test]
fn xray_takes_one_socks_server_with_one_user() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let user = json!({ "user": "u", "pass": "p" });
    let server = json!({ "address": "s.example.com", "port": 1080, "users": [user] });
    let mut crowded = server.clone();
    crowded["users"] = json!([user, user]);
    let mut flat = json!({ "address": "s.example.com", "port": 1080, "user": "u", "pass": "p" });
    flat["servers"] = json!([server, server]);
    for (settings, is_taken) in [
        (json!({ "servers": [server] }), true),
        (json!({ "servers": [server, server] }), false),
        (json!({ "servers": [crowded] }), false),
        (json!({ "servers": [] }), false),
        (flat, true),
    ] {
        let config = json!({ "outbounds": [
            {
                "protocol": "socks", "tag": "proxy", "settings": settings,
                "streamSettings": { "sockopt": { "dialerProxy": "front" } },
            },
            {
                "protocol": "shadowsocks", "tag": "front",
                "settings": {
                    "address": "f.example.com", "port": 8388,
                    "method": "aes-128-gcm", "password": "p",
                },
            },
        ] });
        assert_eq!(parse(&config.to_string()).is_ok(), is_taken, "{settings}");
        let checked = check(&binary, &config);
        assert_eq!(checked.is_ok(), is_taken, "{settings}: {checked:?}");
    }
}

/// Such a node is refused when it is pasted, because the engine would not start with it.
#[test]
fn xray_does_not_start_with_a_node_that_skips_verification() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let config = |security: &str| {
        json!({
            "outbounds": [{
                "protocol": "shadowsocks", "tag": "proxy",
                "settings": {
                    "address": "s.example.com", "port": 8388, "method": "aes-128-gcm",
                    "password": "p",
                },
                "streamSettings": {
                    "security": security, "tlsSettings": { "allowInsecure": true },
                },
            }],
        })
    };
    for (security, is_taken) in [("tls", false), ("none", true)] {
        let config = config(security);
        assert_eq!(parse(&config.to_string()).is_ok(), is_taken, "{security}");
        let checked = check(&binary, &config);
        assert_eq!(checked.is_ok(), is_taken, "{security}: {checked:?}");
    }
}

#[test]
fn xray_refuses_a_broken_fragment() {
    let Some(binary) = std::env::var_os("CM_PROXY_CORE") else {
        return;
    };
    let config = json!({
        "outbounds": [{
            "protocol": "vless", "tag": "proxy",
            "settings": { "address": "v.example.com", "port": 443, "id": "x", "encryption": "bogus" },
        }],
    });
    assert!(check(&binary, &config).is_err());
}
