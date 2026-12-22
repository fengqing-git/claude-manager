//! Pasted Xray JSON: single outbounds and chains.

use cm_model::ProxyProtocol::{Socks5, Trojan, Vless, Wireguard};
use serde_json::json;

use super::*;

pub fn pasted_json() -> Vec<Sample> {
    let mut samples = outbounds();
    samples.extend(socks_behind_a_front());
    samples
}

/// A static IP sold as a SOCKS5 server, reached through a front node.
fn socks_behind_a_front() -> Vec<Sample> {
    vec![
        Core {
            case: "socks5 through shadowsocks",
            input: r#"{"outbounds":[
              {"protocol":"socks","tag":"Static IP","settings":{"address":"203.0.113.10",
                "port":1080,"user":"alice","pass":"s3cr:t"},
                "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
              {"protocol":"shadowsocks","tag":"front","settings":{"address":"ss.example.com",
                "port":8388,"method":"aes-128-gcm","password":"ss-pass"}}]}"#
                .into(),
            protocol: Socks5,
            address: ("203.0.113.10", 1080),
            detail: Some("chained"),
            name: Some("Static IP"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": {
                        "address": "203.0.113.10", "port": 1080, "user": "alice", "pass": "s3cr:t",
                    },
                    "streamSettings": { "sockopt": { "dialerProxy": "proxy-1" } },
                },
                {
                    "protocol": "shadowsocks", "tag": "proxy-1",
                    "settings": {
                        "address": "ss.example.com", "port": 8388,
                        "method": "aes-128-gcm", "password": "ss-pass",
                    },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "socks5 in the servers form through a trojan node still tagged proxy",
            input: r#"{"outbounds":[
              {"protocol":"trojan","tag":"proxy","settings":{"servers":[{"address":"t.example.com",
                "port":443,"password":"tr-pass"}]},"streamSettings":{"security":"tls"}},
              {"protocol":"socks","tag":"exit","settings":{"servers":[{"address":"exit.example.com",
                "port":1080,"users":[{"user":"bob","pass":"s3cr:t","level":1}]}]},
                "proxySettings":{"tag":"proxy"},"mux":{"enabled":true,"concurrency":8}}]}"#
                .into(),
            protocol: Socks5,
            address: ("exit.example.com", 1080),
            detail: Some("chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": { "servers": [{
                        "address": "exit.example.com", "port": 1080,
                        "users": [{ "user": "bob", "pass": "s3cr:t", "level": 1 }],
                    }] },
                    "streamSettings": { "sockopt": { "dialerProxy": "proxy-1" } },
                },
                {
                    "protocol": "trojan", "tag": "proxy-1",
                    "settings": { "servers": [{
                        "address": "t.example.com", "port": 443, "password": "tr-pass",
                    }] },
                    "streamSettings": { "security": "tls" },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "socks5 without a password through vless reality",
            input: format!(
                r#"{{"outbounds":[
                  {{"protocol":"socks","tag":"proxy","settings":{{"address":"203.0.113.11","port":1081}},
                    "streamSettings":{{"network":"raw","sockopt":{{"dialerProxy":"reality"}}}}}},
                  {{"protocol":"vless","tag":"reality","settings":{{"address":"v.example.com",
                    "port":443,"id":"{UUID}","flow":"xtls-rprx-vision","encryption":"none"}},
                    "streamSettings":{{"network":"raw","security":"reality","realitySettings":{{
                      "serverName":"www.example.com","fingerprint":"chrome",
                      "password":"{REALITY_KEY}","shortId":"6ba85179e30d4fc2"}}}}}}]}}"#
            ),
            protocol: Socks5,
            address: ("203.0.113.11", 1081),
            detail: Some("chained"),
            name: None,
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": { "address": "203.0.113.11", "port": 1081 },
                    "streamSettings": {
                        "network": "raw", "sockopt": { "dialerProxy": "proxy-1" },
                    },
                },
                {
                    "protocol": "vless", "tag": "proxy-1",
                    "settings": {
                        "address": "v.example.com", "port": 443, "id": UUID,
                        "flow": "xtls-rprx-vision", "encryption": "none",
                    },
                    "streamSettings": {
                        "network": "raw", "security": "reality",
                        "realitySettings": {
                            "serverName": "www.example.com", "fingerprint": "chrome",
                            "password": REALITY_KEY, "shortId": "6ba85179e30d4fc2",
                        },
                    },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "socks5 over tls through two more socks5 servers",
            input: r#"{"outbounds":[
              {"protocol":"socks","tag":"first","settings":{"address":"198.51.100.40","port":1080}},
              {"protocol":"socks","tag":"exit","settings":{"address":"s.example.com","port":1443,
                "user":"carol","pass":"s3cr:t"},
                "streamSettings":{"security":"tls","sockopt":{"dialerProxy":"second"}}},
              {"protocol":"socks","tag":"second","settings":{"address":"198.51.100.41","port":1080},
                "streamSettings":{"sockopt":{"dialerProxy":"first"}}}]}"#
                .into(),
            protocol: Socks5,
            address: ("s.example.com", 1443),
            detail: Some("TLS · chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": {
                        "address": "s.example.com", "port": 1443, "user": "carol", "pass": "s3cr:t",
                    },
                    "streamSettings": {
                        "security": "tls", "sockopt": { "dialerProxy": "proxy-1" },
                    },
                },
                {
                    "protocol": "socks", "tag": "proxy-1",
                    "settings": { "address": "198.51.100.41", "port": 1080 },
                    "streamSettings": { "sockopt": { "dialerProxy": "proxy-2" } },
                },
                {
                    "protocol": "socks", "tag": "proxy-2",
                    "settings": { "address": "198.51.100.40", "port": 1080 },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "socks5 through hysteria2, which goes over udp",
            input: r#"{"outbounds":[
              {"protocol":"socks","tag":"exit","settings":{"address":"203.0.113.13","port":1080},
                "streamSettings":{"sockopt":{"dialerProxy":"hy2"}}},
              {"protocol":"hysteria","tag":"hy2","settings":{"version":2,"address":"h.example.com",
                "port":443},"streamSettings":{"network":"hysteria","security":"tls",
                "hysteriaSettings":{"version":2,"auth":"hy2-pass"}}}]}"#
                .into(),
            protocol: Socks5,
            address: ("203.0.113.13", 1080),
            detail: Some("chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": { "address": "203.0.113.13", "port": 1080 },
                    "streamSettings": { "sockopt": { "dialerProxy": "proxy-1" } },
                },
                {
                    "protocol": "hysteria", "tag": "proxy-1",
                    "settings": { "version": 2, "address": "h.example.com", "port": 443 },
                    "streamSettings": {
                        "network": "hysteria", "security": "tls",
                        "hysteriaSettings": { "version": 2, "auth": "hy2-pass" },
                    },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "socks5 through wireguard",
            input: format!(
                r#"{{"outbounds":[
                  {{"protocol":"socks","tag":"exit","settings":{{"address":"203.0.113.14","port":1080}},
                    "streamSettings":{{"sockopt":{{"dialerProxy":"wg"}}}}}},
                  {{"protocol":"wireguard","tag":"wg","settings":{{"secretKey":"{WG_PRIVATE}",
                    "address":["10.0.0.2/32"],"peers":[{{"publicKey":"{WG_PUBLIC}",
                    "endpoint":"198.51.100.30:51820"}}]}}}}]}}"#
            ),
            protocol: Socks5,
            address: ("203.0.113.14", 1080),
            detail: Some("chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": { "address": "203.0.113.14", "port": 1080 },
                    "streamSettings": { "sockopt": { "dialerProxy": "proxy-1" } },
                },
                {
                    "protocol": "wireguard", "tag": "proxy-1",
                    "settings": {
                        "secretKey": WG_PRIVATE, "address": ["10.0.0.2/32"],
                        "peers": [{ "publicKey": WG_PUBLIC, "endpoint": "198.51.100.30:51820" }],
                    },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "socks5 through trojan without tls on a private address",
            input: r#"{"outbounds":[
              {"protocol":"socks","tag":"exit","settings":{"address":"203.0.113.12","port":1080},
                "streamSettings":{"sockopt":{"dialerProxy":"near"}}},
              {"protocol":"trojan","tag":"near","settings":{"address":"10.0.0.9","port":8443,
                "password":"tr-pass"}}]}"#
                .into(),
            protocol: Socks5,
            address: ("203.0.113.12", 1080),
            detail: Some("chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "socks", "tag": "proxy",
                    "settings": { "address": "203.0.113.12", "port": 1080 },
                    "streamSettings": { "sockopt": { "dialerProxy": "proxy-1" } },
                },
                {
                    "protocol": "trojan", "tag": "proxy-1",
                    "settings": { "address": "10.0.0.9", "port": 8443, "password": "tr-pass" },
                },
            ] }),
        }
        .sample(),
    ]
}

fn outbounds() -> Vec<Sample> {
    vec![
        Core {
            case: "vless in the vnext form through a socks hop, the old proxySettings way",
            input: format!(
                r#"{{"outbounds":[
                  {{"protocol":"socks","tag":"jump","settings":{{"address":"198.51.100.40","port":1080}}}},
                  {{"protocol":"vless","tag":"exit","settings":{{"vnext":[{{"address":"exit.example.com",
                    "port":443,"users":[{{"id":"{UUID}","encryption":"none"}}]}}]}},
                    "streamSettings":{{"network":"raw","security":"tls"}},
                    "proxySettings":{{"tag":"jump"}}}}]}}"#
            ),
            protocol: Vless,
            address: ("exit.example.com", 443),
            detail: Some("TLS · chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "vless", "tag": "proxy",
                    "settings": { "vnext": [{
                        "address": "exit.example.com", "port": 443,
                        "users": [{ "id": UUID, "encryption": "none" }],
                    }] },
                    "streamSettings": {
                        "network": "raw", "security": "tls", "sockopt": { "dialerProxy": "proxy-1" },
                    },
                },
                {
                    "protocol": "socks", "tag": "proxy-1",
                    "settings": { "address": "198.51.100.40", "port": 1080 },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "trojan dialing through shadowsocks",
            input: r#"{"outbounds":[
              {"protocol":"trojan","tag":"t","settings":{"servers":[{"address":"t.example.com",
                "port":443,"password":"tr-pass"}]},
                "streamSettings":{"security":"tls","sockopt":{"dialerProxy":"hop"}}},
              {"protocol":"shadowsocks","tag":"hop","settings":{"address":"ss.example.com",
                "port":8388,"method":"aes-128-gcm","password":"ss-pass"}}]}"#
                .into(),
            protocol: Trojan,
            address: ("t.example.com", 443),
            detail: Some("TLS · chained"),
            name: Some("t"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "trojan", "tag": "proxy",
                    "settings": { "servers": [{
                        "address": "t.example.com", "port": 443, "password": "tr-pass",
                    }] },
                    "streamSettings": { "security": "tls", "sockopt": { "dialerProxy": "proxy-1" } },
                },
                {
                    "protocol": "shadowsocks", "tag": "proxy-1",
                    "settings": {
                        "address": "ss.example.com", "port": 8388,
                        "method": "aes-128-gcm", "password": "ss-pass",
                    },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "vless over xhttp under its old name, downloading from another server",
            input: format!(
                r#"{{"protocol":"vless","tag":"split","settings":{{"address":"up.example.com",
                   "port":443,"id":"{UUID}","encryption":"none"}},
                   "streamSettings":{{"network":"splithttp","security":"tls",
                     "splithttpSettings":{{"path":"/xh","downloadSettings":{{
                       "address":"down.example.com","port":443,"method":"splithttp","security":"tls",
                       "splithttpSettings":{{"path":"/xh"}}}}}}}}}}"#
            ),
            protocol: Vless,
            address: ("up.example.com", 443),
            detail: Some("XHTTP · TLS"),
            name: Some("split"),
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "up.example.com", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "splithttp", "security": "tls",
                    "splithttpSettings": {
                        "path": "/xh",
                        "downloadSettings": {
                            "address": "down.example.com", "port": 443, "method": "splithttp",
                            "security": "tls", "splithttpSettings": { "path": "/xh" },
                        },
                    },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless downloading from another server, both through a front",
            input: format!(
                r#"{{"outbounds":[
                  {{"protocol":"vless","tag":"exit","settings":{{"address":"up.example.com",
                   "port":443,"id":"{UUID}","encryption":"none"}},
                   "streamSettings":{{"network":"xhttp","security":"tls",
                     "sockopt":{{"dialerProxy":"front","penetrate":false}},
                     "xhttpSettings":{{"path":"/xh","extra":{{"downloadSettings":{{
                       "address":"down.example.com","port":443,"network":"xhttp","security":"tls",
                       "xhttpSettings":{{"path":"/xh"}}}}}}}}}}}},
                  {{"protocol":"trojan","tag":"front","settings":{{"address":"t.example.com",
                   "port":443,"password":"tr-pass"}},"streamSettings":{{"security":"tls"}}}}]}}"#
            ),
            protocol: Vless,
            address: ("up.example.com", 443),
            detail: Some("XHTTP · TLS · chained"),
            name: Some("exit"),
            fragment: json!({ "outbounds": [
                {
                    "protocol": "vless", "tag": "proxy",
                    "settings": {
                        "address": "up.example.com", "port": 443, "id": UUID, "encryption": "none",
                    },
                    "streamSettings": {
                        "network": "xhttp", "security": "tls",
                        "sockopt": { "dialerProxy": "proxy-1", "penetrate": true },
                        "xhttpSettings": {
                            "path": "/xh",
                            "extra": { "downloadSettings": {
                                "address": "down.example.com", "port": 443, "network": "xhttp",
                                "security": "tls", "xhttpSettings": { "path": "/xh" },
                            } },
                        },
                    },
                },
                {
                    "protocol": "trojan", "tag": "proxy-1",
                    "settings": {
                        "address": "t.example.com", "port": 443, "password": "tr-pass",
                    },
                    "streamSettings": { "security": "tls" },
                },
            ] }),
        }
        .sample(),
        Core {
            case: "wireguard outbound with remote dns",
            input: format!(
                r#"{{"protocol":"wireguard","tag":"wg","settings":{{"secretKey":"{WG_PRIVATE}",
                   "address":["10.0.0.2/32"],"peers":[{{"publicKey":"{WG_PUBLIC}",
                   "endpoint":"198.51.100.30:51820"}}],"remoteDNS":["9.9.9.9"]}}}}"#
            ),
            protocol: Wireguard,
            address: ("198.51.100.30", 51820),
            detail: None,
            name: Some("wg"),
            fragment: single(json!({
                "protocol": "wireguard", "tag": "proxy",
                "settings": {
                    "secretKey": WG_PRIVATE, "address": ["10.0.0.2/32"],
                    "peers": [{ "publicKey": WG_PUBLIC, "endpoint": "198.51.100.30:51820" }],
                    "remoteDNS": ["9.9.9.9"],
                },
            })),
        }
        .sample(),
        Core {
            case: "pretty vless outbound copied with its comma",
            input: format!(
                "{{\n  \"protocol\": \"vless\",\n  \"tag\": \"proxy\",\n  \"settings\": {{\n    \
                 \"address\": \"v.example.com\",\n    \"port\": 443,\n    \"id\": \"{UUID}\",\n    \
                 \"encryption\": \"none\"\n  }},\n  \"streamSettings\": {{ \"security\": \"tls\" }}\n}},\n"
            ),
            protocol: Vless,
            address: ("v.example.com", 443),
            detail: Some("TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "v.example.com", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": { "security": "tls" },
            })),
        }
        .sample(),
    ]
}
