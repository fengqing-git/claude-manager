use std::net::IpAddr;

use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::summary::{Summary, summarize};
use crate::validate::{self, validate_fragment};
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
        let chain = validate_fragment(&value)?;
        let ordered: Vec<Value> = chain
            .outbounds
            .iter()
            .map(|outbound| Value::Object((*outbound).clone()))
            .collect();
        let value = json!({ "outbounds": ordered });
        let chain = validate_fragment(&value)?;
        let summary = summarize(&chain)?;
        let mut dns_servers = Vec::new();
        for outbound in &chain.outbounds {
            let servers = node::settings(outbound).and_then(|settings| settings.get("remoteDNS"));
            if let (true, Some(servers)) = (node::protocol(outbound) == "wireguard", servers) {
                dns_servers.extend(validate::remote_dns(servers)?);
            }
        }
        let json = Zeroizing::new(value.to_string());
        if json.len() > MAX_SPEC {
            return Err(LinkError::TooLong);
        }
        Ok(Self {
            json,
            summary,
            dns_servers,
        })
    }

    /// The fragment as stored: compact JSON.
    pub fn as_json(&self) -> &str {
        &self.json
    }

    /// The fragment's `outbounds`, to merge into a full Xray config.
    pub fn value(&self) -> Value {
        serde_json::from_str(&self.json).unwrap_or(Value::Null)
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
