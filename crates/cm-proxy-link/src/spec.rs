use std::net::IpAddr;

use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::summary::{Summary, summarize};
use crate::validate::{self, Chain, validate_fragment};
use crate::{LinkError, MAX_INPUT, MAX_SPEC, names, node};

/// A validated Xray config fragment, `{"outbounds": [...]}`, whose first outbound is the entry,
/// tagged [`ENTRY_TAG`](crate::ENTRY_TAG), followed by the hops it goes through. Holds secrets
/// (UUIDs, passwords, keys): never log it.
#[derive(Clone, PartialEq, Eq)]
pub struct CoreSpec {
    json: Zeroizing<String>,
    summary: Summary,
    dns_servers: Vec<IpAddr>,
}

impl std::fmt::Debug for CoreSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CoreSpec(<redacted>)")
    }
}

impl CoreSpec {
    /// Checks a fragment from storage, an account copy or the company again before use.
    pub fn from_json(json: &str) -> Result<Self, LinkError> {
        if json.len() > MAX_INPUT {
            return Err(LinkError::TooLong);
        }
        // serde_json's messages quote the offending value, which may be a secret.
        let value: Value = serde_json::from_str(json).map_err(|_| LinkError::Malformed)?;
        Self::build(value)
    }

    /// Brings setting names to Xray's spelling, validates, and puts the outbounds in hop order,
    /// the entry first: Xray routes to its first outbound by default.
    pub(crate) fn build(value: Value) -> Result<Self, LinkError> {
        let value = names::normalize(value)?;
        let spec = Self::of_chain(&validate_fragment(&value)?)?;
        if !spec.fits_storage() {
            return Err(LinkError::TooLong);
        }
        Ok(spec)
    }

    /// The fragment of a chain that was checked, whatever its size.
    pub(crate) fn of_chain(chain: &Chain<'_>) -> Result<Self, LinkError> {
        let summary = summarize(chain)?;
        let mut dns_servers = Vec::new();
        for outbound in &chain.outbounds {
            let servers = node::settings(outbound).and_then(|settings| settings.get("remoteDNS"));
            if let (true, Some(servers)) = (node::protocol(outbound) == "wireguard", servers) {
                dns_servers.extend(validate::remote_dns(servers)?);
            }
        }
        let value = json!({ "outbounds": chain.outbounds });
        Ok(Self {
            json: Zeroizing::new(value.to_string()),
            summary,
            dns_servers,
        })
    }

    /// The fragment as stored: compact JSON.
    pub fn as_json(&self) -> &str {
        &self.json
    }

    /// Whether it is small enough to be stored ([`MAX_SPEC`]). Only a joined route may not be.
    pub fn fits_storage(&self) -> bool {
        self.json.len() <= MAX_SPEC
    }

    /// The fragment's `outbounds`, to merge into a full Xray config.
    pub fn value(&self) -> Value {
        serde_json::from_str(&self.json).unwrap_or(Value::Null)
    }

    /// The fragment as Xray runs it. A node saved before XHTTP's own downloads were sent through
    /// the next hop too gets that here; what is stored stays as it is.
    pub fn engine_json(&self) -> Zeroizing<String> {
        let mut fragment = self.value();
        let outbounds = fragment.get_mut("outbounds").and_then(Value::as_array_mut);
        for outbound in outbounds
            .into_iter()
            .flatten()
            .filter_map(Value::as_object_mut)
        {
            let next = node::next_hop(outbound).ok().flatten().map(str::to_owned);
            if let Some(next) = next {
                node::set_next_hop(outbound, &next);
            }
        }
        Zeroizing::new(fragment.to_string())
    }

    /// Protocol, node address and description, as when the fragment was read.
    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    /// The DNS servers a WireGuard profile names (its outbound's `remoteDNS`), which Xray
    /// queries through the tunnel. Empty for other protocols and for profiles without any,
    /// where Xray falls back to Cloudflare's resolvers, also through the tunnel.
    pub fn dns_servers(&self) -> Vec<IpAddr> {
        self.dns_servers.clone()
    }
}
