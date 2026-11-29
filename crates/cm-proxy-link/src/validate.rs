//! What an Xray fragment may contain. It runs on the host behind the account's gateway, so it
//! must not leave through anything but its own node: no freedom, blackhole, DNS or loopback
//! outbounds, no hops out of the fragment, no interfaces or socket marks, no local name
//! resolution of destinations, no files or environment variables read on this machine, no
//! reverse tunnels.

use std::net::IpAddr;

use serde_json::Value;

use crate::error::{CONFIG_KEYS, known_name};
use crate::fragment::Object;
use crate::stream::security;
use crate::text::decode_base64;
use crate::{ENTRY_TAG, LinkError, node};

const MAX_OUTBOUNDS: usize = 8;
const MAX_TAG_BYTES: usize = 64;
const MAX_REMOTE_DNS: usize = 4;

pub(crate) const PROTOCOLS: &[&str] = &[
    "vless",
    "vmess",
    "trojan",
    "shadowsocks",
    "http",
    "socks",
    "hysteria",
    "wireguard",
];

/// Xray outbounds that may not run here, named when refused.
const REFUSED_PROTOCOLS: &[&str] = &[
    "freedom",
    "direct",
    "blackhole",
    "block",
    "dns",
    "loopback",
    "masque",
];

const OUTBOUND_KEYS: &[&str] = &[
    "protocol",
    "tag",
    "settings",
    "streamSettings",
    "mux",
    "targetStrategy",
];

const NETWORKS: &[&str] = &[
    "raw",
    "tcp",
    "xhttp",
    "splithttp",
    "kcp",
    "mkcp",
    "grpc",
    "ws",
    "websocket",
    "httpupgrade",
    "hysteria",
];

/// Settings that pick the host's interfaces or socket options, write TLS secrets to a file,
/// fetch ECH configs on their own, or open a reverse tunnel into this machine.
const FORBIDDEN_KEYS: &[&str] = &[
    "interface",
    "mark",
    "tproxy",
    "customSockopt",
    "masterKeyLog",
    "echSockopt",
    "reverse",
    "xdriveSettings",
    "masqueSettings",
];

/// Masks that reach resolvers, STUN servers or raw sockets of their own.
const FORBIDDEN_MASKS: &[&str] = &["realm", "xdns", "xicmp"];

/// Keys Xray reads `env:` values for.
const ENV_KEYS: &[&str] = &["address", "port", "remotePorts", "remoteIPs"];

/// The fragment's outbounds in hop order: the one tagged [`ENTRY_TAG`] first, then each hop
/// it goes through.
pub(crate) struct Chain<'a> {
    pub(crate) outbounds: Vec<&'a Object>,
}

pub(crate) fn validate_fragment(value: &Value) -> Result<Chain<'_>, LinkError> {
    let fragment = value.as_object().ok_or(LinkError::Malformed)?;
    if let Some(key) = fragment.keys().find(|key| *key != "outbounds") {
        return Err(LinkError::Forbidden(known_name(key, CONFIG_KEYS)));
    }
    let list = fragment
        .get("outbounds")
        .and_then(Value::as_array)
        .ok_or(LinkError::Missing("outbound"))?;
    if list.is_empty() {
        return Err(LinkError::Missing("outbound"));
    }
    if list.len() > MAX_OUTBOUNDS {
        return Err(LinkError::forbidden("too many outbounds"));
    }
    let outbounds = list
        .iter()
        .map(|item| item.as_object().ok_or(LinkError::Malformed))
        .collect::<Result<Vec<_>, _>>()?;
    for outbound in &outbounds {
        check_outbound(outbound)?;
    }
    chain(&outbounds)
}

fn check_outbound(outbound: &Object) -> Result<(), LinkError> {
    if let Some(key) = outbound
        .keys()
        .find(|key| !OUTBOUND_KEYS.contains(&key.as_str()))
    {
        return Err(LinkError::Forbidden(known_name(
            key,
            &["sendThrough", "proxySettings"],
        )));
    }
    let protocol = node::protocol(outbound);
    if !PROTOCOLS.contains(&protocol) {
        return Err(
            match REFUSED_PROTOCOLS
                .iter()
                .find(|refused| **refused == protocol)
            {
                Some(refused) => LinkError::Forbidden(format!("protocol {refused}")),
                None => LinkError::forbidden("unknown protocol"),
            },
        );
    }
    match outbound.get("tag").map(Value::as_str) {
        None => return Err(LinkError::Missing("tag")),
        Some(Some(tag)) if (1..=MAX_TAG_BYTES).contains(&tag.len()) => {}
        Some(_) => return Err(LinkError::Invalid("tag")),
    }
    if !is_as_is(outbound.get("targetStrategy")) {
        return Err(LinkError::forbidden("targetStrategy"));
    }
    let settings = node::settings(outbound).ok_or(LinkError::Missing("settings"))?;
    check_keys(settings, Place::Inside)?;
    if let Some(stream) = outbound.get("streamSettings") {
        check_stream(
            stream
                .as_object()
                .ok_or(LinkError::Invalid("streamSettings"))?,
        )?;
    }
    if let Some(mux) = outbound.get("mux") {
        check_keys(
            mux.as_object().ok_or(LinkError::Invalid("mux"))?,
            Place::Inside,
        )?;
    }
    let (host, _) = node::address(outbound).ok_or(LinkError::Missing("server"))??;
    if is_cleartext(outbound) && node::requires_transport_security(&host) {
        return Err(LinkError::unsupported("security=none"));
    }
    match protocol {
        "hysteria" => check_hysteria(outbound, settings),
        "wireguard" => check_wireguard(settings),
        _ => Ok(()),
    }
}

/// Plain VLESS (without VLESS Encryption) or Trojan with no TLS or REALITY in front.
pub(crate) fn is_cleartext(outbound: &Object) -> bool {
    if security::is_encrypted(node::stream(outbound)) {
        return false;
    }
    match node::protocol(outbound) {
        "trojan" => true,
        "vless" => node::account(outbound)
            .and_then(|account| account.get("encryption"))
            .and_then(Value::as_str)
            .is_none_or(|encryption| encryption == "none"),
        _ => false,
    }
}

fn check_stream(stream: &Object) -> Result<(), LinkError> {
    if let Some(network) = stream.get("network") {
        let network = network.as_str().ok_or(LinkError::Invalid("network"))?;
        if !NETWORKS.contains(&network.to_ascii_lowercase().as_str()) {
            return Err(LinkError::unsupported("network"));
        }
    }
    if let Some(security) = stream.get("security")
        && !matches!(security.as_str(), Some("" | "none" | "tls" | "reality"))
    {
        return Err(LinkError::unsupported("security"));
    }
    // A stream-level address redirects the connection (Xray uses it for XDRIVE).
    for key in ["address", "port", "method"] {
        if stream.contains_key(key) {
            return Err(LinkError::forbidden(key));
        }
    }
    let mut rest = stream.clone();
    if let Some(sockopt) = rest.remove("sockopt") {
        let sockopt = sockopt.as_object().ok_or(LinkError::Invalid("sockopt"))?;
        check_keys(sockopt, Place::Sockopt)?;
    }
    check_keys(&rest, Place::Inside)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    /// `streamSettings.sockopt` of an outbound, where `dialerProxy` names its next hop.
    Sockopt,
    Inside,
}

/// Refuses forbidden settings at any depth. Header maps are skipped: their keys are header
/// names.
fn check_keys(object: &Object, place: Place) -> Result<(), LinkError> {
    for (key, value) in object {
        if key.ends_with("File") {
            let known = known_name(key, &["certificateFile", "keyFile"]);
            return Err(LinkError::Forbidden(known));
        }
        if FORBIDDEN_KEYS.contains(&key.as_str()) {
            return Err(LinkError::forbidden(key));
        }
        let is_forbidden = match key.as_str() {
            "dialerProxy" => place != Place::Sockopt,
            "domainStrategy" | "targetStrategy" => !is_as_is(Some(value)),
            "addressPortStrategy" => !matches!(value.as_str(), Some("" | "none")),
            "echConfigList" => value.as_str().is_some_and(|list| list.contains("://")),
            "type" => value
                .as_str()
                .is_some_and(|kind| FORBIDDEN_MASKS.contains(&kind)),
            _ => false,
        };
        if is_forbidden {
            let name = FORBIDDEN_MASKS
                .iter()
                .find(|mask| value.as_str() == Some(**mask) && key == "type")
                .map_or(key.as_str(), |mask| mask);
            return Err(LinkError::forbidden(name));
        }
        let reads_env = ENV_KEYS.contains(&key.as_str())
            && value
                .as_str()
                .is_some_and(|text| text.trim_start().starts_with("env:"));
        if reads_env {
            return Err(LinkError::forbidden("env"));
        }
        match value {
            Value::Object(_) if key == "headers" => {}
            Value::Object(inner) => check_keys(inner, Place::Inside)?,
            Value::Array(items) => {
                for item in items {
                    if let Value::Object(inner) = item {
                        check_keys(inner, Place::Inside)?;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn is_as_is(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(value) => value
            .as_str()
            .is_some_and(|strategy| strategy.is_empty() || strategy.eq_ignore_ascii_case("asis")),
    }
}

fn check_hysteria(outbound: &Object, settings: &Object) -> Result<(), LinkError> {
    if settings.get("version").and_then(Value::as_u64) != Some(2) {
        return Err(LinkError::forbidden("hysteria version"));
    }
    let network = outbound
        .get("streamSettings")
        .and_then(|stream| stream.get("network"))
        .and_then(Value::as_str);
    if network != Some("hysteria") {
        return Err(LinkError::Invalid("network"));
    }
    Ok(())
}

/// Keys and peers that Xray will accept; `remoteDNS` holds IP addresses only.
fn check_wireguard(settings: &Object) -> Result<(), LinkError> {
    check_wireguard_key(settings, "secretKey")?;
    let peers = settings
        .get("peers")
        .and_then(Value::as_array)
        .filter(|peers| !peers.is_empty())
        .ok_or(LinkError::Missing("peers"))?;
    for peer in peers {
        let peer = peer.as_object().ok_or(LinkError::Malformed)?;
        node::endpoint_address(peer.get("endpoint").ok_or(LinkError::Missing("endpoint"))?)?;
        check_wireguard_key(peer, "publicKey")?;
        if peer.contains_key("preSharedKey") {
            check_wireguard_key(peer, "preSharedKey")?;
        }
    }
    if let Some(servers) = settings.get("remoteDNS") {
        remote_dns(servers)?;
    }
    Ok(())
}

fn check_wireguard_key(object: &Object, name: &'static str) -> Result<(), LinkError> {
    let key = object.get(name).ok_or(LinkError::Missing(name))?;
    let is_key = key.as_str().is_some_and(|key| {
        let is_hex = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
        is_hex || decode_base64(key).is_some_and(|bytes| bytes.len() == 32)
    });
    if is_key {
        Ok(())
    } else {
        Err(LinkError::Invalid(name))
    }
}

/// WireGuard's `remoteDNS`: up to four IP addresses.
pub(crate) fn remote_dns(value: &Value) -> Result<Vec<IpAddr>, LinkError> {
    let invalid = || LinkError::Invalid("remoteDNS");
    let list = value.as_array().ok_or_else(invalid)?;
    if list.len() > MAX_REMOTE_DNS {
        return Err(invalid());
    }
    list.iter()
        .map(|server| server.as_str()?.parse::<IpAddr>().ok())
        .collect::<Option<Vec<_>>>()
        .ok_or_else(invalid)
}

/// Orders the outbounds along their hops and checks that they form one chain inside the
/// fragment.
fn chain<'a>(outbounds: &[&'a Object]) -> Result<Chain<'a>, LinkError> {
    let tags: Vec<&str> = outbounds
        .iter()
        .map(|outbound| {
            outbound
                .get("tag")
                .and_then(Value::as_str)
                .unwrap_or_default()
        })
        .collect();
    for (index, current) in tags.iter().enumerate() {
        if tags[..index].contains(current) {
            return Err(LinkError::forbidden("duplicate tag"));
        }
    }
    let mut index = tags
        .iter()
        .position(|tag| *tag == ENTRY_TAG)
        .ok_or_else(|| LinkError::forbidden("no outbound tagged proxy"))?;
    if node::protocol(outbounds[index]) == "socks" {
        // SOCKS5 is dialed natively, without Xray.
        return Err(LinkError::forbidden("socks entry"));
    }
    let mut visited = vec![index];
    while let Some(next) = node::next_hop(outbounds[index])? {
        index = tags
            .iter()
            .position(|tag| *tag == next)
            .ok_or_else(|| LinkError::forbidden("hop outside the fragment"))?;
        if visited.contains(&index) {
            return Err(LinkError::forbidden("hop loop"));
        }
        visited.push(index);
    }
    if visited.len() != outbounds.len() {
        return Err(LinkError::forbidden("unused outbound"));
    }
    Ok(Chain {
        outbounds: visited.into_iter().map(|index| outbounds[index]).collect(),
    })
}
