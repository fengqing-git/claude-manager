//! Pasted Xray JSON: single outbounds and chains.

use cm_model::ProxyProtocol::{Trojan, Vless, Wireguard};
use serde_json::json;

use super::*;

pub fn pasted_json() -> Vec<Sample> {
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
