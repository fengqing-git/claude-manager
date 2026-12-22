//! Saved proxies joined into one route, and what the daemon asks of a route: how many servers
//! it has, whether it starts over UDP, and the parts of it that can be tried on their own.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use cm_model::{Host, ProxyCredentials, ProxyProtocol};
use secrecy::ExposeSecret;
use serde_json::{Value, json};

use crate::fragment::{self, Object};
use crate::validate::{self, Chain, is_one_of, validate_fragment};
use crate::{CoreSpec, ENTRY_TAG, LinkError, node};

/// One saved proxy of a route.
#[derive(Debug, Clone, Copy)]
pub enum Hop<'a> {
    Socks {
        host: &'a Host,
        port: NonZeroU16,
        credentials: Option<&'a ProxyCredentials>,
    },
    Node(&'a CoreSpec),
}

/// A SOCKS5 server that ends a route.
#[derive(Debug, Clone)]
pub struct SocksExit {
    pub host: Host,
    pub port: NonZeroU16,
    pub credentials: Option<ProxyCredentials>,
}

impl CoreSpec {
    /// The route through `hops` as one node, the exit first: each goes through the next, and
    /// this computer connects to the last. Not limited by [`MAX_SPEC`](crate::MAX_SPEC), since
    /// it is not stored.
    pub fn join(hops: &[Hop<'_>]) -> Result<CoreSpec, LinkError> {
        // On its own a node runs exactly as it is stored.
        if let [Hop::Node(spec)] = hops {
            return Ok((*spec).clone());
        }
        let mut outbounds = Vec::new();
        for hop in hops {
            match *hop {
                Hop::Socks {
                    host,
                    port,
                    credentials,
                } => outbounds.push(socks_outbound(host, port, credentials)?),
                Hop::Node(spec) => outbounds.extend(spec.outbounds()?),
            }
        }
        node::set_hops(&mut outbounds);
        let value = json!({ "outbounds": outbounds });
        Self::of_chain(&validate_fragment(&value)?)
    }

    /// How many servers it goes through.
    pub fn server_count(&self) -> usize {
        self.outbounds().map_or(0, |outbounds| outbounds.len())
    }

    /// The same route without its first `skipped` servers: what the front nodes do on their
    /// own. `None` when nothing is left. Only to run, not to store: a SOCKS5 server may be all
    /// that is left, which [`from_json`](Self::from_json) refuses.
    pub fn without_exits(&self, skipped: usize) -> Option<CoreSpec> {
        let mut fronts: Vec<Object> = self.outbounds().ok()?.into_iter().skip(skipped).collect();
        fronts.first_mut()?.insert("tag".into(), json!(ENTRY_TAG));
        let chain = Chain {
            outbounds: fronts.iter().collect(),
        };
        Self::of_chain(&chain).ok()
    }

    /// Whether this computer reaches the node over UDP (Hysteria 2, WireGuard, mKCP, XHTTP
    /// over HTTP/3 only), which a front node may not carry.
    pub fn is_dialed_over_udp(&self) -> bool {
        self.outbounds()
            .is_ok_and(|outbounds| outbounds.last().is_some_and(is_over_udp))
    }

    /// The exit as a plain SOCKS5 server, to log in to it through the front nodes alone.
    /// `None` when it speaks anything else, or SOCKS5 inside TLS or another transport.
    pub fn socks_exit(&self) -> Option<SocksExit> {
        let summary = self.summary();
        let outbounds = self.outbounds().ok()?;
        let exit = outbounds.first()?;
        if summary.protocol != ProxyProtocol::Socks5 || !is_bare(exit) {
            return None;
        }
        Some(SocksExit {
            host: summary.host.clone(),
            port: summary.port,
            credentials: validate::check_socks(exit).ok()?,
        })
    }

    /// In hop order, the exit first. An error rather than an empty list: a route that lost one
    /// of its hops would go around it.
    fn outbounds(&self) -> Result<Vec<Object>, LinkError> {
        serde_json::from_str::<BTreeMap<String, Vec<Object>>>(self.as_json())
            .ok()
            .and_then(|mut fragment| fragment.remove("outbounds"))
            .ok_or(LinkError::Malformed)
    }
}

fn socks_outbound(
    host: &Host,
    port: NonZeroU16,
    credentials: Option<&ProxyCredentials>,
) -> Result<Object, LinkError> {
    let mut settings = fragment::server(host, port);
    if let Some(credentials) = credentials {
        // Xray connects without an account when the name is empty.
        credentials.validate().map_err(|_| LinkError::Credentials)?;
        settings.insert("user".into(), json!(credentials.username));
        settings.insert("pass".into(), json!(credentials.password.expose_secret()));
    }
    Ok(fragment::outbound("socks", settings, None))
}

fn is_over_udp(outbound: &Object) -> bool {
    if matches!(node::protocol(outbound), "hysteria" | "wireguard") {
        return true;
    }
    let Some(stream) = node::stream(outbound) else {
        return false;
    };
    let network = stream
        .get("network")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match network.to_ascii_lowercase().as_str() {
        "kcp" | "mkcp" | "hysteria" => true,
        "xhttp" | "splithttp" => is_http3(stream) || node::downloads(stream).any(is_http3),
        _ => false,
    }
}

/// Whether XHTTP runs over HTTP/3, as Xray decides it: TLS that offers `h3` alone, in a list or
/// as text.
fn is_http3(stream: &Object) -> bool {
    let is_tls = stream
        .get("security")
        .is_some_and(|security| is_one_of(security, &["tls"]));
    let alpn = stream.get("tlsSettings").and_then(|tls| tls.get("alpn"));
    is_tls && (alpn == Some(&json!(["h3"])) || alpn == Some(&json!("h3")))
}

/// Whether the outbound's protocol goes over TCP as it is: no TLS, other transport or mask
/// around it.
fn is_bare(outbound: &Object) -> bool {
    let Some(stream) = outbound.get("streamSettings") else {
        return true;
    };
    let is_plain = |path: &str, plain: &[&str]| {
        stream
            .pointer(path)
            .is_none_or(|value| is_one_of(value, plain))
    };
    is_plain("/network", &["raw", "tcp"])
        && is_plain("/security", &["", "none"])
        && is_plain("/rawSettings/header/type", &["none"])
        && is_plain("/tcpSettings/header/type", &["none"])
        && stream.get("finalmask").is_none()
}
