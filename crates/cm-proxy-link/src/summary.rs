//! What a fragment says about itself that is safe to show: protocol, node address, and a short
//! description built only from fixed names, never from the fragment's own strings.

use std::num::NonZeroU16;

use cm_model::{Host, ProxyProtocol};
use serde_json::Value;

use crate::fragment::Object;
use crate::schemes::shadowsocks::known_method;
use crate::stream::network;
use crate::validate::{self, Chain};
use crate::{LinkError, node};

/// A node's secret-free description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub protocol: ProxyProtocol,
    /// The server the node connects to (for WireGuard, its first peer).
    pub host: Host,
    pub port: NonZeroU16,
    /// Short and secret-free, such as "REALITY · Vision" or "WebSocket · TLS".
    pub detail: Option<String>,
    /// Whether traffic to the node travels unencrypted: VLESS without TLS, REALITY or VLESS
    /// Encryption, or Trojan without TLS. Xray allows that only for private addresses.
    pub is_insecure: bool,
}

pub(crate) fn summarize(chain: &Chain<'_>) -> Result<Summary, LinkError> {
    let entry = chain.outbounds[0];
    let protocol = match node::protocol(entry) {
        "vless" => ProxyProtocol::Vless,
        "vmess" => ProxyProtocol::Vmess,
        "trojan" => ProxyProtocol::Trojan,
        "shadowsocks" => ProxyProtocol::Shadowsocks,
        "http" => ProxyProtocol::Http,
        "hysteria" => ProxyProtocol::Hysteria2,
        "wireguard" => ProxyProtocol::Wireguard,
        "socks" => ProxyProtocol::Socks5,
        _ => return Err(LinkError::forbidden("unknown protocol")),
    };
    let (host, port) = chain
        .outbounds
        .iter()
        .find_map(|outbound| node::address(outbound))
        .ok_or(LinkError::Missing("server"))??;
    let mut parts = describe(entry);
    if chain.outbounds.len() > 1 {
        parts.push("chained");
    }
    Ok(Summary {
        protocol,
        host,
        port,
        detail: (!parts.is_empty()).then(|| parts.join(" · ")),
        is_insecure: validate::is_cleartext(entry),
    })
}

fn describe(entry: &Object) -> Vec<&'static str> {
    let stream = node::stream(entry);
    let stream_value = entry.get("streamSettings");
    let mut parts = Vec::new();
    match node::protocol(entry) {
        "vless" | "vmess" | "trojan" => {
            let transport = stream_value.and_then(network::display_name);
            match transport {
                Some(transport) => {
                    parts.push(transport);
                    parts.extend(security_name(stream));
                }
                None => {
                    parts.extend(security_name(stream));
                    let flow = node::account(entry)
                        .and_then(|account| account.get("flow"))
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if flow.starts_with("xtls-rprx-vision") {
                        parts.push("Vision");
                    }
                    if parts.is_empty() {
                        parts.push("TCP");
                    }
                }
            }
            if has_vless_encryption(entry) {
                parts.push("ML-KEM");
            }
        }
        "shadowsocks" => {
            let method = node::server_settings(entry)
                .and_then(|server| server.get("method"))
                .and_then(Value::as_str)
                .and_then(known_method);
            parts.extend(method);
            parts.extend(stream_value.and_then(network::display_name));
            parts.extend(security_name(stream));
        }
        "http" | "socks" => parts.extend(security_name(stream)),
        "hysteria" => {
            let masks = stream_value
                .and_then(|stream| stream.pointer("/finalmask/udp"))
                .and_then(Value::as_array);
            for mask in masks.into_iter().flatten() {
                match mask.get("type").and_then(Value::as_str) {
                    Some("salamander") if mask.pointer("/settings/packetSize").is_some() => {
                        parts.push("gecko");
                    }
                    Some("salamander") => parts.push("salamander"),
                    Some("udphop") => parts.push("port hopping"),
                    _ => {}
                }
            }
            let congestion = stream_value
                .and_then(|stream| stream.pointer("/finalmask/quicParams/congestion"))
                .and_then(Value::as_str);
            if matches!(congestion, Some("brutal" | "force-brutal")) {
                parts.push("Brutal");
            }
        }
        _ => {}
    }
    parts
}

fn security_name(stream: Option<&Object>) -> Option<&'static str> {
    match stream?.get("security")?.as_str()? {
        "tls" => Some("TLS"),
        "reality" => Some("REALITY"),
        _ => None,
    }
}

fn has_vless_encryption(entry: &Object) -> bool {
    node::protocol(entry) == "vless"
        && node::account(entry)
            .and_then(|account| account.get("encryption"))
            .and_then(Value::as_str)
            .is_some_and(|encryption| encryption != "none")
}
