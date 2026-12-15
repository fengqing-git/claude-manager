//! VLESS, VMess and Trojan links.

use cm_model::ProxyProtocol::{Trojan, Vless, Vmess};
use serde_json::json;

use super::*;

pub fn vless() -> Vec<Sample> {
    vec![
        Core {
            case: "vless reality vision",
            input: format!(
                "vless://{UUID}@reality.example.com:443?encryption=none&flow=xtls-rprx-vision\
                 &security=reality&sni=www.microsoft.com&fp=chrome&pbk={REALITY_KEY}\
                 &sid=6ba85179e30d4fc2&spx=%2F&type=tcp&headerType=none#JP%20REALITY"
            ),
            protocol: Vless,
            address: ("reality.example.com", 443),
            detail: Some("REALITY · Vision"),
            name: Some("JP REALITY"),
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "reality.example.com", "port": 443, "id": UUID,
                    "encryption": "none", "flow": "xtls-rprx-vision",
                },
                "streamSettings": {
                    "network": "raw", "security": "reality",
                    "realitySettings": {
                        "serverName": "www.microsoft.com", "fingerprint": "chrome",
                        "password": REALITY_KEY, "shortId": "6ba85179e30d4fc2", "spiderX": "/",
                    },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless reality without fingerprint",
            input: format!(
                "vless://{UUID}@r2.example.com:8443?security=reality&sni=www.apple.com\
                 &pbk={REALITY_KEY}"
            ),
            protocol: Vless,
            address: ("r2.example.com", 8443),
            detail: Some("REALITY"),
            name: None,
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "r2.example.com", "port": 8443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "raw", "security": "reality",
                    "realitySettings": { "serverName": "www.apple.com", "password": REALITY_KEY },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless xhttp reality with extra",
            input: format!(
                "vless://{UUID}@x.example.com:443?security=reality&sni=www.apple.com\
                 &pbk={REALITY_KEY}&type=xhttp&path=%2Fxh&mode=stream-one\
                 &extra=%7B%22xPaddingBytes%22%3A%22100-1000%22%7D#XHTTP"
            ),
            protocol: Vless,
            address: ("x.example.com", 443),
            detail: Some("XHTTP · REALITY"),
            name: Some("XHTTP"),
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "x.example.com", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "xhttp", "security": "reality",
                    "xhttpSettings": {
                        "path": "/xh", "mode": "stream-one",
                        "extra": { "xPaddingBytes": "100-1000" },
                    },
                    "realitySettings": { "serverName": "www.apple.com", "password": REALITY_KEY },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless xhttp with a download connection of its own",
            input: format!(
                "vless://{UUID}@up.example.com:443?security=tls&sni=up.example.com&type=xhttp\
                 &path=%2Fxh&extra=%7B%22downloadSettings%22%3A%7B%22address%22%3A%22\
                 down.example.com%22%2C%22port%22%3A443%2C%22network%22%3A%22xhttp%22%2C\
                 %22security%22%3A%22tls%22%2C%22xhttpSettings%22%3A%7B%22path%22%3A%22\
                 %2Fxh%22%7D%7D%7D"
            ),
            protocol: Vless,
            address: ("up.example.com", 443),
            detail: Some("XHTTP · TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "up.example.com", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "xhttp", "security": "tls",
                    "xhttpSettings": {
                        "path": "/xh",
                        "extra": { "downloadSettings": {
                            "address": "down.example.com", "port": 443, "network": "xhttp",
                            "security": "tls", "xhttpSettings": { "path": "/xh" },
                        } },
                    },
                    "tlsSettings": { "serverName": "up.example.com" },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless websocket tls with early data",
            input: format!(
                "vless://{UUID}@203.0.113.10:443?encryption=none&security=tls\
                 &sni=cdn.example.com&alpn=h2%2Chttp%2F1.1&fp=firefox&type=ws\
                 &host=cdn.example.com&path=%2Fray%3Fed%3D2560#WS"
            ),
            protocol: Vless,
            address: ("203.0.113.10", 443),
            detail: Some("WebSocket · TLS"),
            name: Some("WS"),
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "203.0.113.10", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "ws", "security": "tls",
                    "wsSettings": { "path": "/ray?ed=2560", "host": "cdn.example.com" },
                    "tlsSettings": {
                        "serverName": "cdn.example.com", "fingerprint": "firefox",
                        "alpn": ["h2", "http/1.1"],
                    },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless websocket through a cdn address names the server after the host",
            input: format!(
                "vless://{UUID}@104.16.0.1:443?security=tls&type=ws&host=edge.example.com\
                 &path=%2F"
            ),
            protocol: Vless,
            address: ("104.16.0.1", 443),
            detail: Some("WebSocket · TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "104.16.0.1", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "ws", "security": "tls",
                    "wsSettings": { "path": "/", "host": "edge.example.com" },
                    "tlsSettings": { "serverName": "edge.example.com" },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless grpc multi mode",
            input: format!(
                "vless://{UUID}@grpc.example.com:443?security=tls&type=grpc&serviceName=gsvc\
                 &mode=multi&authority=grpc.example.com&sni=grpc.example.com#gRPC"
            ),
            protocol: Vless,
            address: ("grpc.example.com", 443),
            detail: Some("gRPC · TLS"),
            name: Some("gRPC"),
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "grpc.example.com", "port": 443, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "grpc", "security": "tls",
                    "grpcSettings": {
                        "serviceName": "gsvc", "authority": "grpc.example.com", "multiMode": true,
                    },
                    "tlsSettings": { "serverName": "grpc.example.com" },
                },
            })),
        }
        .sample(),
        Core {
            case: "vless httpupgrade without tls to a private ipv6 address",
            input: format!(
                "vless://{UUID}@[fd00::7]:8080?type=httpupgrade&host=up.example.com\
                 &path=%2Fup"
            ),
            protocol: Vless,
            address: ("fd00::7", 8080),
            detail: Some("HTTPUpgrade"),
            name: None,
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "fd00::7", "port": 8080, "id": UUID, "encryption": "none",
                },
                "streamSettings": {
                    "network": "httpupgrade",
                    "httpupgradeSettings": { "path": "/up", "host": "up.example.com" },
                },
            })),
        }
        .insecure(),
        Core {
            case: "vless encryption with vision",
            input: format!(
                "vless://{UUID}@e.example.com:443?encryption=mlkem768x25519plus.native.0rtt.\
                 {VLESS_ENCRYPTION_KEY}&flow=xtls-rprx-vision"
            ),
            protocol: Vless,
            address: ("e.example.com", 443),
            detail: Some("Vision · ML-KEM"),
            name: None,
            fragment: single(json!({
                "protocol": "vless", "tag": "proxy",
                "settings": {
                    "address": "e.example.com", "port": 443, "id": UUID,
                    "encryption": format!("mlkem768x25519plus.native.0rtt.{VLESS_ENCRYPTION_KEY}"),
                    "flow": "xtls-rprx-vision",
                },
            })),
        }
        .sample(),
    ]
}

pub fn vmess() -> Vec<Sample> {
    vec![
        Core {
            case: "vmess websocket tls (url-safe unpadded base64)",
            input: "vmess://eyJ2IjogIjIiLCAicHMiOiAiVk1lc3MgV1Mg5p2x5LqsIiwgImFkZCI6ICJ2bS5leGFtcGxlLmNvbSIsICJwb3J0IjogIjQ0MyIsICJpZCI6ICJiODMxMzgxZC02MzI0LTRkNTMtYWQ0Zi04Y2RhNDhiMzA4MTEiLCAiYWlkIjogIjAiLCAic2N5IjogImF1dG8iLCAibmV0IjogIndzIiwgInR5cGUiOiAibm9uZSIsICJob3N0IjogImNkbi5leGFtcGxlLmNvbSIsICJwYXRoIjogIi92bT9lZD0yMDQ4IiwgInRscyI6ICJ0bHMiLCAic25pIjogImNkbi5leGFtcGxlLmNvbSIsICJhbHBuIjogImgyLGh0dHAvMS4xIiwgImZwIjogImNocm9tZSJ9".into(),
            protocol: Vmess,
            address: ("vm.example.com", 443),
            detail: Some("WebSocket · TLS"),
            name: Some("VMess WS 東京"),
            fragment: single(json!({
                "protocol": "vmess", "tag": "proxy",
                "settings": {
                    "address": "vm.example.com", "port": 443, "id": UUID, "security": "auto",
                },
                "streamSettings": {
                    "network": "ws", "security": "tls",
                    "wsSettings": { "path": "/vm?ed=2048", "host": "cdn.example.com" },
                    "tlsSettings": {
                        "serverName": "cdn.example.com", "fingerprint": "chrome",
                        "alpn": ["h2", "http/1.1"],
                    },
                },
            })),
        }
        .sample(),
        Core {
            case: "vmess tcp with alter id (numbers as numbers)",
            input: "vmess://eyJ2IjogIjIiLCAicHMiOiAicGxhaW4iLCAiYWRkIjogIjIwMy4wLjExMy43IiwgInBvcnQiOiAxMDA4NiwgImlkIjogImI4MzEzODFkLTYzMjQtNGQ1My1hZDRmLThjZGE0OGIzMDgxMSIsICJhaWQiOiAyLCAic2N5IjogImFlcy0xMjgtZ2NtIiwgIm5ldCI6ICJ0Y3AiLCAidHlwZSI6ICJub25lIiwgInRscyI6ICIifQ==".into(),
            protocol: Vmess,
            address: ("203.0.113.7", 10086),
            detail: Some("TCP"),
            name: Some("plain"),
            fragment: single(json!({
                "protocol": "vmess", "tag": "proxy",
                "settings": {
                    "address": "203.0.113.7", "port": 10086, "id": UUID, "security": "aes-128-gcm",
                },
            })),
        }
        .sample(),
        Core {
            case: "vmess mkcp with seed and header",
            input: format!(
                "vmess://{UUID}@k.example.com:8443?type=kcp&headerType=wechat-video&seed=kcp-seed"
            ),
            protocol: Vmess,
            address: ("k.example.com", 8443),
            detail: Some("mKCP"),
            name: None,
            fragment: single(json!({
                "protocol": "vmess", "tag": "proxy",
                "settings": { "address": "k.example.com", "port": 8443, "id": UUID, "security": "auto" },
                "streamSettings": {
                    "network": "kcp",
                    "finalmask": { "udp": [
                        { "type": "mkcp-legacy", "settings": { "value": "kcp-seed" } },
                        { "type": "mkcp-legacy", "settings": { "header": "wechat" } },
                    ] },
                },
            })),
        }
        .sample(),
        Core {
            case: "vmess raw with http camouflage",
            input: format!(
                "vmess://{UUID}@203.0.113.5:80?type=tcp&headerType=http&host=www.bing.com\
                 &path=%2Fa%2C%2Fb"
            ),
            protocol: Vmess,
            address: ("203.0.113.5", 80),
            detail: Some("HTTP obfs"),
            name: None,
            fragment: single(json!({
                "protocol": "vmess", "tag": "proxy",
                "settings": { "address": "203.0.113.5", "port": 80, "id": UUID, "security": "auto" },
                "streamSettings": {
                    "network": "raw",
                    "rawSettings": { "header": {
                        "type": "http",
                        "request": { "path": ["/a", "/b"], "headers": { "Host": ["www.bing.com"] } },
                    } },
                },
            })),
        }
        .sample(),
        Core {
            case: "vmess standard form",
            input: format!(
                "vmess://{UUID}@std.example.com:8443?encryption=chacha20-poly1305\
                 &security=tls&type=httpupgrade&path=%2Fhu#std"
            ),
            protocol: Vmess,
            address: ("std.example.com", 8443),
            detail: Some("HTTPUpgrade · TLS"),
            name: Some("std"),
            fragment: single(json!({
                "protocol": "vmess", "tag": "proxy",
                "settings": {
                    "address": "std.example.com", "port": 8443, "id": UUID,
                    "security": "chacha20-poly1305",
                },
                "streamSettings": {
                    "network": "httpupgrade", "security": "tls",
                    "httpupgradeSettings": { "path": "/hu" },
                    "tlsSettings": {},
                },
            })),
        }
        .sample(),
    ]
}

pub fn trojan() -> Vec<Sample> {
    vec![
        Core {
            case: "trojan saying not to skip verification",
            input: "trojan://S3cret%40pass@trojan.example.com:443?sni=front.example.com\
                    &allowInsecure=0#Trojan%20%F0%9F%87%AF%F0%9F%87%B5"
                .into(),
            protocol: Trojan,
            address: ("trojan.example.com", 443),
            detail: Some("TLS"),
            name: Some("Trojan 🇯🇵"),
            fragment: single(json!({
                "protocol": "trojan", "tag": "proxy",
                "settings": {
                    "address": "trojan.example.com", "port": 443, "password": "S3cret@pass",
                },
                "streamSettings": {
                    "network": "raw", "security": "tls",
                    "tlsSettings": { "serverName": "front.example.com" },
                },
            })),
        }
        .sample(),
        Core {
            case: "trojan websocket with peer",
            input: "trojan://tr-pass@t2.example.com:443?type=ws&path=%2Ftj&host=t2.example.com\
                    &peer=t2.example.com"
                .into(),
            protocol: Trojan,
            address: ("t2.example.com", 443),
            detail: Some("WebSocket · TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "trojan", "tag": "proxy",
                "settings": { "address": "t2.example.com", "port": 443, "password": "tr-pass" },
                "streamSettings": {
                    "network": "ws", "security": "tls",
                    "wsSettings": { "path": "/tj", "host": "t2.example.com" },
                    "tlsSettings": { "serverName": "t2.example.com" },
                },
            })),
        }
        .sample(),
        Core {
            case: "trojan grpc",
            input:
                "trojan://tr-pass@tg.example.com:443?type=grpc&serviceName=tg&sni=tg.example.com"
                    .into(),
            protocol: Trojan,
            address: ("tg.example.com", 443),
            detail: Some("gRPC · TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "trojan", "tag": "proxy",
                "settings": { "address": "tg.example.com", "port": 443, "password": "tr-pass" },
                "streamSettings": {
                    "network": "grpc", "security": "tls",
                    "grpcSettings": { "serviceName": "tg" },
                    "tlsSettings": { "serverName": "tg.example.com" },
                },
            })),
        }
        .sample(),
        Core {
            case: "trojan with ech, a pinned certificate and another name to verify",
            input: format!(
                "trojan://tr-pass@ech.example.com:443?sni=ech.example.com&ech={}&pcs={}\
                 &vcn=origin.example.com",
                ECH_CONFIG.replace('+', "%2B").replace('=', "%3D"),
                CERT_HASH.replace(':', "%3A")
            ),
            protocol: Trojan,
            address: ("ech.example.com", 443),
            detail: Some("TLS"),
            name: None,
            fragment: single(json!({
                "protocol": "trojan", "tag": "proxy",
                "settings": { "address": "ech.example.com", "port": 443, "password": "tr-pass" },
                "streamSettings": {
                    "network": "raw", "security": "tls",
                    "tlsSettings": {
                        "serverName": "ech.example.com", "echConfigList": ECH_CONFIG,
                        "pinnedPeerCertSha256": CERT_HASH_HEX,
                        "verifyPeerCertByName": "origin.example.com",
                    },
                },
            })),
        }
        .sample(),
        Core {
            case: "trojan without tls on a private network",
            input: "trojan://tr-pass@192.168.1.20:8080?security=none".into(),
            protocol: Trojan,
            address: ("192.168.1.20", 8080),
            detail: Some("TCP"),
            name: None,
            fragment: single(json!({
                "protocol": "trojan", "tag": "proxy",
                "settings": { "address": "192.168.1.20", "port": 8080, "password": "tr-pass" },
            })),
        }
        .insecure(),
    ]
}
