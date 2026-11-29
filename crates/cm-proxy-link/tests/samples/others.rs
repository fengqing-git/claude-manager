//! Shadowsocks, Hysteria 2 and HTTP links.

use cm_model::ProxyProtocol::{Http, Hysteria2, Shadowsocks};
use serde_json::json;

use super::*;

pub fn shadowsocks() -> Vec<Sample> {
    vec![
        Core {
            case: "shadowsocks sip002 base64",
            input: "ss://Y2hhY2hhMjAtaWV0Zi1wb2x5MTMwNTpQYTU1LXcwcmQh@ss.example.com:8388#SS"
                .into(),
            protocol: Shadowsocks,
            address: ("ss.example.com", 8388),
            detail: Some("chacha20-ietf-poly1305"),
            name: Some("SS"),
            fragment: single(json!({
                "protocol": "shadowsocks", "tag": "proxy",
                "settings": {
                    "address": "ss.example.com", "port": 8388,
                    "method": "chacha20-ietf-poly1305", "password": "Pa55-w0rd!",
                },
            })),
        }
        .sample(),
        Core {
            case: "shadowsocks 2022 in clear",
            input:
                "ss://2022-blake3-aes-128-gcm:1ueXlKjXmMFS0U6TTva9cA%3D%3D@[2001:db8::2]:443#SS2022"
                    .into(),
            protocol: Shadowsocks,
            address: ("2001:db8::2", 443),
            detail: Some("2022-blake3-aes-128-gcm"),
            name: Some("SS2022"),
            fragment: single(json!({
                "protocol": "shadowsocks", "tag": "proxy",
                "settings": {
                    "address": "2001:db8::2", "port": 443,
                    "method": "2022-blake3-aes-128-gcm", "password": SS2022_KEY,
                },
            })),
        }
        .sample(),
        Core {
            case: "shadowsocks legacy",
            input: "ss://YWVzLTI1Ni1nY206bGVnYWN5LXBhNTVAMTk4LjUxLjEwMC40OjgzODg=#legacy".into(),
            protocol: Shadowsocks,
            address: ("198.51.100.4", 8388),
            detail: Some("aes-256-gcm"),
            name: Some("legacy"),
            fragment: single(json!({
                "protocol": "shadowsocks", "tag": "proxy",
                "settings": {
                    "address": "198.51.100.4", "port": 8388,
                    "method": "aes-256-gcm", "password": "legacy-pa55",
                },
            })),
        }
        .sample(),
    ]
}

fn hysteria_outbound(host: &str, port: u16, stream: serde_json::Value) -> serde_json::Value {
    single(json!({
        "protocol": "hysteria", "tag": "proxy",
        "settings": { "address": host, "port": port, "version": 2 },
        "streamSettings": stream,
    }))
}

pub fn hysteria() -> Vec<Sample> {
    vec![
        Core {
            case: "hysteria2 salamander",
            input: "hysteria2://hy2-p%40ss@hy2.example.com:443/?sni=hy2.example.com&obfs=salamander\
                    &obfs-password=obfs-secret#HY2"
                .into(),
            protocol: Hysteria2,
            address: ("hy2.example.com", 443),
            detail: Some("salamander"),
            name: Some("HY2"),
            fragment: hysteria_outbound("hy2.example.com", 443, json!({
                "network": "hysteria",
                "hysteriaSettings": { "version": 2, "auth": "hy2-p@ss" },
                "security": "tls",
                "tlsSettings": { "serverName": "hy2.example.com", "alpn": ["h3"] },
                "finalmask": { "udp": [
                    { "type": "salamander", "settings": { "password": "obfs-secret" } },
                ] },
            })),
        }
        .sample(),
        Core {
            case: "hy2 multi-port with a pinned certificate it asks to trust",
            input: format!(
                "hy2://letmein@hop.example.com:443,20000-30000?sni=hop.example.com\
                 &pinSHA256={CERT_HASH}&insecure=1#hop"
            ),
            protocol: Hysteria2,
            address: ("hop.example.com", 443),
            detail: Some("port hopping"),
            name: Some("hop"),
            fragment: hysteria_outbound("hop.example.com", 443, json!({
                "network": "hysteria",
                "hysteriaSettings": { "version": 2, "auth": "letmein" },
                "security": "tls",
                "tlsSettings": {
                    "serverName": "hop.example.com", "pinnedPeerCertSha256": CERT_HASH_HEX,
                    "alpn": ["h3"],
                },
                "finalmask": { "udp": [{
                    "type": "udphop",
                    "settings": {
                        "mode": "intervallocal,intervalremote", "remotePorts": "443,20000-30000",
                    },
                }] },
            })),
        }
        .sample(),
        Core {
            case: "hy2 default port, mport and bandwidth",
            input: "hy2://pw@m.example.com?mport=40000-41000&upmbps=50&downmbps=200".into(),
            protocol: Hysteria2,
            address: ("m.example.com", 443),
            detail: Some("port hopping · Brutal"),
            name: None,
            fragment: hysteria_outbound("m.example.com", 443, json!({
                "network": "hysteria",
                "hysteriaSettings": { "version": 2, "auth": "pw" },
                "security": "tls",
                "tlsSettings": { "alpn": ["h3"] },
                "finalmask": {
                    "udp": [{
                        "type": "udphop",
                        "settings": {
                            "mode": "intervallocal,intervalremote", "remotePorts": "40000-41000",
                        },
                    }],
                    "quicParams": {
                        "congestion": "brutal", "brutalUp": "50mbps", "brutalDown": "200mbps",
                    },
                },
            })),
        }
        .sample(),
        Core {
            case: "hysteria2 gecko",
            input: "hysteria2://pw@g.example.com:8443?obfs=gecko&obfs-password=gk&minPacketSize=600\
                    &maxPacketSize=1100"
                .into(),
            protocol: Hysteria2,
            address: ("g.example.com", 8443),
            detail: Some("gecko"),
            name: None,
            fragment: hysteria_outbound("g.example.com", 8443, json!({
                "network": "hysteria",
                "hysteriaSettings": { "version": 2, "auth": "pw" },
                "security": "tls",
                "tlsSettings": { "alpn": ["h3"] },
                "finalmask": { "udp": [
                    { "type": "salamander", "settings": { "password": "gk", "packetSize": "600-1100" } },
                ] },
            })),
        }
        .sample(),
    ]
}

pub fn http() -> Vec<Sample> {
    vec![
        Core {
            case: "http with credentials",
            input: "http://user:p%3Ass@198.51.100.20:3128#office".into(),
            protocol: Http,
            address: ("198.51.100.20", 3128),
            detail: None,
            name: Some("office"),
            fragment: single(json!({
                "protocol": "http", "tag": "proxy",
                "settings": {
                    "address": "198.51.100.20", "port": 3128, "user": "user", "pass": "p:ss",
                },
            })),
        }
        .sample(),
        Core {
            case: "https default port",
            input: "https://bob:pw@secure.example.com?sni=proxy.example.com".into(),
            protocol: Http,
            address: ("secure.example.com", 443),
            detail: Some("TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "http", "tag": "proxy",
                "settings": {
                    "address": "secure.example.com", "port": 443, "user": "bob", "pass": "pw",
                },
                "streamSettings": {
                    "network": "raw", "security": "tls",
                    "tlsSettings": { "serverName": "proxy.example.com" },
                },
            })),
        }
        .sample(),
    ]
}
