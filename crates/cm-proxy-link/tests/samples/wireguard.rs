//! WireGuard links and wg-quick profiles.

use cm_model::ProxyProtocol::Wireguard;
use serde_json::json;

use super::*;

pub fn wireguard() -> Vec<Sample> {
    let encode = |key: &str| {
        key.replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D")
    };
    vec![
        Core {
            case: "wireguard link",
            input: format!(
                "wireguard://{WG_PRIVATE}@wg.example.com:51820?publickey={}&presharedkey={}\
                 &address=10.7.0.2%2F32%2Cfd00%3A%3A2&reserved=1%2C2%2C3&mtu=1280&dns=1.1.1.1#WG",
                encode(WG_PUBLIC),
                encode(WG_PRESHARED)
            ),
            protocol: Wireguard,
            address: ("wg.example.com", 51820),
            detail: None,
            name: Some("WG"),
            fragment: single(json!({
                "protocol": "wireguard", "tag": "proxy",
                "settings": {
                    "secretKey": WG_PRIVATE,
                    "address": ["10.7.0.2/32", "fd00::2/128"],
                    "peers": [{
                        "publicKey": WG_PUBLIC, "preSharedKey": WG_PRESHARED,
                        "endpoint": "wg.example.com:51820",
                    }],
                    "noKernelTun": true, "mtu": 1280, "reserved": [1, 2, 3],
                    "remoteDNS": ["1.1.1.1"],
                },
            })),
        }
        .sample(),
        Core {
            case: "wg-quick profile",
            input: format!(
                "# Name = Home Lab\n[Interface]\nPrivateKey = {WG_PRIVATE_2}\n\
                 Address = 10.66.0.2/32, fd42::2/128\nDNS = 10.66.0.1, home.lan\nMTU = 1420\n\
                 PostUp = iptables -A FORWARD -j ACCEPT\n\n[Peer]\nPublicKey = {WG_PUBLIC}\n\
                 AllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = [2001:db8::51]:51820\n\
                 PersistentKeepalive = 25\n"
            ),
            protocol: Wireguard,
            address: ("2001:db8::51", 51820),
            detail: None,
            name: Some("Home Lab"),
            fragment: single(json!({
                "protocol": "wireguard", "tag": "proxy",
                "settings": {
                    "secretKey": WG_PRIVATE_2,
                    "address": ["10.66.0.2/32", "fd42::2/128"],
                    "peers": [{
                        "publicKey": WG_PUBLIC, "endpoint": "[2001:db8::51]:51820",
                        "keepAlive": 25,
                    }],
                    "noKernelTun": true, "mtu": 1420, "remoteDNS": ["10.66.0.1"],
                },
            })),
        }
        .sample(),
        Core {
            case: "wg-quick profile with split tunnel and warp reserved bytes",
            input: format!(
                "[Interface]\nPrivateKey = {WG_PRIVATE}\nAddress = 172.16.0.2\n\n[Peer]\n\
                 PublicKey = {WG_PUBLIC}\nAllowedIPs = 10.0.0.0/8\nEndpoint = 162.159.192.1:2408\n\
                 Reserved = 7,8,9\n"
            ),
            protocol: Wireguard,
            address: ("162.159.192.1", 2408),
            detail: None,
            name: None,
            fragment: single(json!({
                "protocol": "wireguard", "tag": "proxy",
                "settings": {
                    "secretKey": WG_PRIVATE,
                    "address": ["172.16.0.2/32"],
                    "peers": [{
                        "publicKey": WG_PUBLIC, "endpoint": "162.159.192.1:2408",
                        "allowedIPs": ["10.0.0.0/8"],
                    }],
                    "noKernelTun": true, "reserved": [7, 8, 9],
                },
            })),
        }
        .sample(),
    ]
}
