//! Reading an Xray outbound: its protocol, the server it dials, the hop it goes through.
//! Settings come flat (`settings.address`) or in the older `vnext` / `servers` lists.

use std::num::NonZeroU16;

use cm_model::{Host, ProxyCredentials};
use serde_json::{Value, json};

use crate::fragment::Object;
use crate::uri::{parse_host, parse_port, split_authority};
use crate::{ENTRY_TAG, LinkError};

pub(crate) fn protocol(outbound: &Object) -> &str {
    outbound
        .get("protocol")
        .and_then(Value::as_str)
        .unwrap_or_default()
}

pub(crate) fn stream(outbound: &Object) -> Option<&Object> {
    outbound.get("streamSettings").and_then(Value::as_object)
}

pub(crate) fn settings(outbound: &Object) -> Option<&Object> {
    outbound.get("settings").and_then(Value::as_object)
}

/// The settings object that names the server Xray connects to: flat, or else the first of the
/// list its protocol has. Xray ignores the other protocols' list.
pub(crate) fn server_settings(outbound: &Object) -> Option<&Object> {
    let settings = settings(outbound)?;
    if settings.contains_key("address") {
        return Some(settings);
    }
    let list = match protocol(outbound) {
        "vless" | "vmess" => "vnext",
        "trojan" | "shadowsocks" | "http" | "socks" => "servers",
        _ => return None,
    };
    settings.get(list)?.as_array()?.first()?.as_object()
}

/// The account fields (`id`, `flow`, `encryption`): flat like the address, or the first user of
/// `vnext`.
pub(crate) fn account(outbound: &Object) -> Option<&Object> {
    let server = server_settings(outbound)?;
    let is_flat = settings(outbound)?.contains_key("address");
    match server.get("users").and_then(Value::as_array) {
        Some(users) if !is_flat => users.first()?.as_object(),
        _ => Some(server),
    }
}

/// The `user` and `pass` of a SOCKS account, if it has them: both or neither.
pub(crate) fn credentials(account: &Object) -> Result<Option<ProxyCredentials>, LinkError> {
    let text = |key: &str| account.get(key).and_then(Value::as_str);
    match (text("user"), text("pass")) {
        (None, None) => Ok(None),
        (Some(username), Some(password)) => {
            let credentials = ProxyCredentials {
                username: username.to_owned(),
                password: password.to_owned().into(),
            };
            credentials.validate().map_err(|_| LinkError::Credentials)?;
            Ok(Some(credentials))
        }
        _ => Err(LinkError::Credentials),
    }
}

/// Where the outbound connects, if it names a server. WireGuard dials its first peer.
pub(crate) fn address(outbound: &Object) -> Option<Result<(Host, NonZeroU16), LinkError>> {
    if protocol(outbound) == "wireguard" {
        let endpoint = settings(outbound)?
            .get("peers")?
            .as_array()?
            .first()?
            .get("endpoint")?;
        return Some(endpoint_address(endpoint));
    }
    let server = server_settings(outbound)?;
    let host = server.get("address")?;
    Some(server_address(host, server.get("port")))
}

fn server_address(host: &Value, port: Option<&Value>) -> Result<(Host, NonZeroU16), LinkError> {
    let host = host
        .as_str()
        .and_then(|host| parse_host(host).ok())
        .ok_or(LinkError::Host)?;
    let port = port
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok())
        .and_then(NonZeroU16::new)
        .ok_or(LinkError::Port)?;
    Ok((host, port))
}

/// A WireGuard peer's `host:port` or `[v6]:port`.
pub(crate) fn endpoint_address(endpoint: &Value) -> Result<(Host, NonZeroU16), LinkError> {
    let endpoint = endpoint.as_str().ok_or(LinkError::Host)?;
    match split_authority(endpoint)? {
        (host, Some(port)) => Ok((parse_host(host)?, parse_port(port)?)),
        (_, None) => Err(LinkError::Port),
    }
}

/// The tag this outbound dials through: `streamSettings.sockopt.dialerProxy`.
pub(crate) fn next_hop(outbound: &Object) -> Result<Option<&str>, LinkError> {
    let dialer = outbound
        .get("streamSettings")
        .and_then(|stream| stream.get("sockopt"))
        .and_then(|sockopt| sockopt.get("dialerProxy"));
    match dialer {
        None => Ok(None),
        Some(tag) => tag
            .as_str()
            .filter(|tag| !tag.is_empty())
            .map(Some)
            .ok_or(LinkError::Invalid("dialerProxy")),
    }
}

/// Points the outbound's `dialerProxy` at `tag`, for XHTTP's own download connection too:
/// without `penetrate` Xray opens that one straight from this computer.
pub(crate) fn set_next_hop(outbound: &mut Object, tag: &str) {
    let stream = outbound
        .entry("streamSettings")
        .or_insert_with(|| json!({}));
    if let Value::Object(stream) = stream {
        let has_download = downloads(stream).next().is_some();
        let sockopt = stream.entry("sockopt").or_insert_with(|| json!({}));
        if let Value::Object(sockopt) = sockopt {
            sockopt.insert("dialerProxy".into(), json!(tag));
            if has_download {
                sockopt.insert("penetrate".into(), json!(true));
            }
        }
    }
}

/// The stream settings of XHTTP's own download connection, wherever Xray may take them from.
pub(crate) fn downloads(stream: &Object) -> impl Iterator<Item = &Object> {
    ["xhttpSettings", "splithttpSettings"]
        .into_iter()
        .filter_map(move |key| stream.get(key))
        .flat_map(|settings| {
            ["/downloadSettings", "/extra/downloadSettings"].map(|path| settings.pointer(path))
        })
        .flatten()
        .filter_map(Value::as_object)
}

/// Tags the outbounds `proxy`, `proxy-1`, `proxy-2`, … in the order they are in, and sends each
/// through the next.
pub(crate) fn set_hops(outbounds: &mut [Object]) {
    let last = outbounds.len().saturating_sub(1);
    for (position, outbound) in outbounds.iter_mut().enumerate() {
        outbound.insert("tag".into(), json!(hop_tag(position)));
        if position < last {
            set_next_hop(outbound, &hop_tag(position + 1));
        }
    }
}

fn hop_tag(position: usize) -> String {
    match position {
        0 => ENTRY_TAG.to_owned(),
        hop => format!("{ENTRY_TAG}-{hop}"),
    }
}

/// Whether an address needs TLS, REALITY or VLESS Encryption in front of plain VLESS or Trojan:
/// Xray refuses those in the clear unless the server is private (its own rule, copied).
pub(crate) fn requires_transport_security(host: &Host) -> bool {
    const PRIVATE_SUFFIXES: &[&str] = &[
        "lan",
        "localdomain",
        "example",
        "invalid",
        "localhost",
        "test",
        "local",
        "home.arpa",
        "internal",
    ];
    match host {
        Host::Ipv4(ip) => !(ip.is_private() || ip.is_loopback() || ip.is_link_local()),
        Host::Ipv6(ip) => {
            let is_unique_local = ip.segments()[0] & 0xfe00 == 0xfc00;
            let is_link_local = ip.segments()[0] & 0xffc0 == 0xfe80;
            !(is_unique_local || is_link_local || ip.is_loopback())
        }
        Host::Domain(name) => {
            let is_private = !name.contains('.')
                || PRIVATE_SUFFIXES
                    .iter()
                    .any(|suffix| name == suffix || name.ends_with(&format!(".{suffix}")));
            !is_private
        }
    }
}
