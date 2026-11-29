//! WireGuard, as Xray's `wireguard` outbound: v2rayN's
//! `wireguard://privatekey@host:port?publickey=…&address=…&reserved=…&mtu=…&dns=…#name`, or a
//! wg-quick profile (`[Interface]` / `[Peer]`). The profile's DNS servers become `remoteDNS`,
//! which Xray queries through the tunnel.

use std::net::IpAddr;
use std::num::NonZeroU16;

use cm_model::{Host, authority};
use serde_json::{Map, Value, json};

use super::Parsed;
use crate::LinkError;
use crate::fragment::{Fragment, outbound, put};
use crate::stream::final_mask;
use crate::text::{clean_name, decode_base64, encode_base64, split_list};
use crate::uri::{Link, parse_host, parse_port, split_authority};

const MAX_DNS_SERVERS: usize = 4;
const FULL_TUNNEL: [&str; 2] = ["0.0.0.0/0", "::/0"];
const MIN_MTU: u16 = 576;

#[derive(Default)]
struct Interface {
    private_key: Option<String>,
    addresses: Vec<String>,
    dns: Vec<IpAddr>,
    mtu: Option<String>,
}

#[derive(Default)]
struct Peer {
    public_key: Option<String>,
    preshared_key: Option<String>,
    endpoint: Option<String>,
    allowed_ips: Vec<String>,
    keepalive: Option<String>,
    reserved: Option<String>,
}

pub(super) fn read_link(rest: &str) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let query = &link.query;
    let interface = Interface {
        private_key: link.user(),
        addresses: query.get("address").map(owned_list).unwrap_or_default(),
        dns: query.get("dns").map(dns_servers).unwrap_or_default(),
        mtu: query.get("mtu").map(str::to_owned),
    };
    let host = link.host()?;
    let port = link.port(None)?;
    let peer = Peer {
        public_key: query
            .any(&["publickey", "public_key", "peer_public_key"])
            .map(str::to_owned),
        preshared_key: query
            .any(&["presharedkey", "preshared_key", "pre_shared_key"])
            .map(str::to_owned),
        keepalive: query.get("keepalive").map(str::to_owned),
        reserved: query.get("reserved").map(str::to_owned),
        ..Peer::default()
    };
    let settings = settings(&interface, &[(peer, host, port)])?;
    let stream = final_mask(query)?.map(|mask| json!({ "finalmask": mask }));
    Ok(core(settings, stream, link.name))
}

/// Whether the text is a wg-quick profile.
pub(super) fn is_profile(text: &str) -> bool {
    text.lines()
        .any(|line| line.trim().eq_ignore_ascii_case("[Interface]"))
}

pub(super) fn read_profile(text: &str) -> Result<Parsed, LinkError> {
    let mut interface = Interface::default();
    let mut peers: Vec<Peer> = Vec::new();
    let mut in_peer = false;
    let mut name = None;
    let mut has_section = false;
    for line in text.lines() {
        let line = line.trim();
        if let Some(comment) = line.strip_prefix(['#', ';']) {
            // A comment above the first section names the profile.
            if !has_section && name.is_none() {
                name = profile_name(comment);
            }
            continue;
        }
        if line.eq_ignore_ascii_case("[Interface]") {
            (in_peer, has_section) = (false, true);
            continue;
        }
        if line.eq_ignore_ascii_case("[Peer]") {
            (in_peer, has_section) = (true, true);
            peers.push(Peer::default());
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.split(['#', ';']).next().unwrap_or_default().trim();
        match (in_peer, peers.last_mut()) {
            (true, Some(peer)) => read_peer_line(peer, &key, value),
            _ => read_interface_line(&mut interface, &key, value),
        }
    }
    if peers.is_empty() {
        return Err(LinkError::Missing("peer"));
    }
    let peers = peers
        .into_iter()
        .map(|mut peer| {
            let endpoint = peer.endpoint.take().ok_or(LinkError::Missing("endpoint"))?;
            let (host, port) = split_authority(&endpoint)?;
            let (host, port) = (parse_host(host)?, parse_port(port.ok_or(LinkError::Port)?)?);
            Ok((peer, host, port))
        })
        .collect::<Result<Vec<_>, LinkError>>()?;
    let settings = settings(&interface, &peers)?;
    Ok(core(settings, None, name))
}

fn read_interface_line(interface: &mut Interface, key: &str, value: &str) {
    match key {
        "privatekey" => interface.private_key = Some(value.to_owned()),
        "address" => interface.addresses.extend(owned_list(value)),
        "dns" => interface.dns.extend(dns_servers(value)),
        "mtu" => interface.mtu = Some(value.to_owned()),
        // PostUp and friends are shell commands for wg-quick: never run, never kept.
        _ => {}
    }
}

fn read_peer_line(peer: &mut Peer, key: &str, value: &str) {
    match key {
        "publickey" => peer.public_key = Some(value.to_owned()),
        "presharedkey" => peer.preshared_key = Some(value.to_owned()),
        "endpoint" => peer.endpoint = Some(value.to_owned()),
        "allowedips" => peer.allowed_ips.extend(owned_list(value)),
        "persistentkeepalive" => peer.keepalive = Some(value.to_owned()),
        "reserved" => peer.reserved = Some(value.to_owned()),
        _ => {}
    }
}

/// `# Name = Tokyo`, `# Name: Tokyo` or just `# Tokyo`.
fn profile_name(comment: &str) -> Option<String> {
    let comment = comment.trim();
    let lower = comment.to_ascii_lowercase();
    let named = lower
        .strip_prefix("name")
        .map(str::trim_start)
        .filter(|rest| rest.starts_with(['=', ':']))
        .map(|rest| comment[comment.len() - rest.len() + 1..].to_owned());
    clean_name(named.as_deref().unwrap_or(comment))
}

fn settings(
    interface: &Interface,
    peers: &[(Peer, Host, NonZeroU16)],
) -> Result<Map<String, Value>, LinkError> {
    let mut settings = Map::new();
    let private_key = interface
        .private_key
        .as_deref()
        .ok_or(LinkError::Missing("private key"))?;
    settings.insert("secretKey".into(), json!(key(private_key, "private key")?));
    if interface.addresses.is_empty() {
        return Err(LinkError::Missing("address"));
    }
    let addresses = interface
        .addresses
        .iter()
        .map(|address| prefix(address, true))
        .collect::<Result<Vec<_>, _>>()?;
    settings.insert("address".into(), json!(addresses));
    let peers_value = peers
        .iter()
        .map(|(peer, host, port)| peer_value(peer, host, *port))
        .collect::<Result<Vec<_>, _>>()?;
    settings.insert("peers".into(), Value::Array(peers_value));
    // Kernel TUN exists only on Linux and needs root; the gVisor stack works everywhere.
    settings.insert("noKernelTun".into(), json!(true));
    if let Some(mtu) = &interface.mtu {
        let mtu = mtu
            .parse::<u16>()
            .ok()
            .filter(|mtu| *mtu >= MIN_MTU)
            .ok_or(LinkError::Invalid("mtu"))?;
        settings.insert("mtu".into(), json!(mtu));
    }
    // Xray keeps WARP's reserved bytes for the whole device.
    let reserved_bytes = peers
        .iter()
        .find_map(|(peer, _, _)| peer.reserved.as_deref());
    put(
        &mut settings,
        "reserved",
        reserved_bytes.map(reserved).transpose()?,
    );
    let mut dns = interface.dns.clone();
    dns.dedup();
    dns.truncate(MAX_DNS_SERVERS);
    if !dns.is_empty() {
        let servers: Vec<String> = dns.iter().map(ToString::to_string).collect();
        settings.insert("remoteDNS".into(), json!(servers));
    }
    Ok(settings)
}

fn peer_value(peer: &Peer, host: &Host, port: NonZeroU16) -> Result<Value, LinkError> {
    let mut value = Map::new();
    let public_key = peer
        .public_key
        .as_deref()
        .ok_or(LinkError::Missing("public key"))?;
    value.insert("publicKey".into(), json!(key(public_key, "public key")?));
    if let Some(preshared) = &peer.preshared_key {
        value.insert(
            "preSharedKey".into(),
            json!(key(preshared, "preshared key")?),
        );
    }
    value.insert("endpoint".into(), json!(authority(host, port)));
    if let Some(keepalive) = &peer.keepalive {
        let seconds = keepalive
            .parse::<u16>()
            .map_err(|_| LinkError::Invalid("keepalive"))?;
        if seconds > 0 {
            value.insert("keepAlive".into(), json!(seconds));
        }
    }
    let allowed_ips = peer
        .allowed_ips
        .iter()
        .map(|ip| prefix(ip, false))
        .collect::<Result<Vec<_>, _>>()?;
    // Xray's default is the full tunnel.
    let is_full_tunnel = allowed_ips.is_empty()
        || allowed_ips.len() == 2
            && FULL_TUNNEL
                .iter()
                .all(|ip| allowed_ips.iter().any(|a| a == ip));
    if !is_full_tunnel {
        value.insert("allowedIPs".into(), json!(allowed_ips));
    }
    Ok(Value::Object(value))
}

/// A 32-byte WireGuard key, re-encoded as standard base64.
fn key(text: &str, name: &'static str) -> Result<String, LinkError> {
    match decode_base64(text) {
        Some(bytes) if bytes.len() == 32 => Ok(encode_base64(&bytes)),
        _ => Err(LinkError::Invalid(name)),
    }
}

/// An address with its prefix length; a bare interface address gets a host prefix.
fn prefix(text: &str, is_interface: bool) -> Result<String, LinkError> {
    let invalid = || {
        LinkError::Invalid(if is_interface {
            "address"
        } else {
            "allowed IPs"
        })
    };
    let (address, length) = match text.split_once('/') {
        Some((address, length)) => (address, Some(length)),
        None => (text, None),
    };
    let address: IpAddr = address.trim().parse().map_err(|_| invalid())?;
    let max = if address.is_ipv4() { 32 } else { 128 };
    let length = match length {
        Some(length) => length.trim().parse::<u8>().map_err(|_| invalid())?,
        None => max,
    };
    if length > max {
        return Err(invalid());
    }
    Ok(format!("{address}/{length}"))
}

/// Three bytes, as `1,2,3` or base64 (Cloudflare WARP's client id).
fn reserved(text: &str) -> Result<Value, LinkError> {
    let invalid = || LinkError::Invalid("reserved");
    let bytes = if text.contains(',') || text.bytes().all(|b| b.is_ascii_digit()) {
        split_list(text)
            .into_iter()
            .map(|item| item.parse::<u8>().map_err(|_| invalid()))
            .collect::<Result<Vec<_>, _>>()?
    } else {
        decode_base64(text).ok_or_else(invalid)?
    };
    if bytes.len() != 3 {
        return Err(invalid());
    }
    Ok(json!(bytes))
}

/// `DNS` lists resolvers and search domains; only the resolvers are kept.
fn dns_servers(text: &str) -> Vec<IpAddr> {
    split_list(text)
        .into_iter()
        .filter_map(|item| item.parse().ok())
        .collect()
}

fn owned_list(text: &str) -> Vec<String> {
    split_list(text).into_iter().map(str::to_owned).collect()
}

fn core(settings: Map<String, Value>, stream: Option<Value>, name: Option<String>) -> Parsed {
    Parsed::Core {
        fragment: Fragment::outbound(outbound("wireguard", settings, stream)),
        name,
    }
}
