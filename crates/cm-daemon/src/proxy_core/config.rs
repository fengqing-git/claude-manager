//! The whole proxy engine configuration for one launch: the node's outbounds behind a SOCKS5
//! inbound on 127.0.0.1 with fresh credentials, nothing else. It goes to the engine on stdin
//! and is wiped from memory after.

use std::collections::BTreeSet;
use std::fmt;

use base64::Engine;
use cm_instance::{ProxyAuth, ProxyConfig};
use cm_proxy_link::{CoreSpec, ENTRY_TAG};
use serde_json::{Map, Value, json};
use zeroize::{Zeroize, Zeroizing};

/// The inbound's tag, which routing sends to the entry outbound.
const INBOUND_TAG: &str = "gateway";
/// Room for the largest configuration, so it is never reallocated (and copied) while written.
const CONFIG_CAPACITY: usize = 16 * 1024;
/// Random bytes in each inbound credential.
const CREDENTIAL_BYTES: usize = 24;

/// The node a core runs: a proxy's validated engine fragment. Holds secrets.
#[derive(Clone)]
pub(crate) struct Node(Zeroizing<String>);

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Node(<redacted>)")
    }
}

impl Node {
    pub(crate) fn of(spec: &CoreSpec) -> Self {
        Self(spec.engine_json())
    }

    #[cfg(test)]
    pub(crate) fn from_fragment(fragment: &str) -> Self {
        Self(Zeroizing::new(fragment.to_owned()))
    }
}

/// The local SOCKS5 inbound of one launch.
pub(super) struct Inbound {
    pub(super) port: u16,
    username: Zeroizing<String>,
    password: Zeroizing<String>,
}

impl fmt::Debug for Inbound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inbound")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

impl Inbound {
    /// Fresh random credentials on `port`.
    pub(super) fn generate(port: u16) -> Result<Self, getrandom::Error> {
        Ok(Self {
            port,
            username: credential()?,
            password: credential()?,
        })
    }

    /// What the gateway and every other caller dial.
    pub(super) fn proxy_config(&self) -> ProxyConfig {
        ProxyConfig {
            host: "127.0.0.1".to_owned(),
            port: self.port,
            auth: Some(ProxyAuth {
                username: self.username.to_string(),
                password: self.password.clone(),
            }),
        }
    }

    pub(super) fn username(&self) -> &str {
        &self.username
    }

    pub(super) fn password(&self) -> &str {
        &self.password
    }
}

fn credential() -> Result<Zeroizing<String>, getrandom::Error> {
    let mut bytes = Zeroizing::new([0u8; CREDENTIAL_BYTES]);
    getrandom::fill(bytes.as_mut())?;
    Ok(Zeroizing::new(
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes.as_ref()),
    ))
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ConfigError {
    #[error("the proxy's engine settings are not an object")]
    NotAnObject,
    #[error("the proxy's engine settings have no entry outbound")]
    NoEntry,
    #[error("the proxy engine's configuration could not be written")]
    Write(#[source] serde_json::Error),
}

/// How long a connection may sit idle before the engine closes it: one day.
const IDLE_LIMIT_SECS: u32 = 86_400;

/// The configuration that runs `node` behind `inbound`: everything the inbound accepts goes
/// to the entry outbound, which also comes first (where the engine sends anything no rule
/// matches). No log, DNS, API, statistics or outbound of its own.
pub(super) fn build(node: &Node, inbound: &Inbound) -> Result<Zeroizing<String>, ConfigError> {
    let mut fragment = Wiped(serde_json::from_str(&node.0).map_err(|_| ConfigError::NotAnObject)?);
    let parts = fragment.0.as_object_mut().ok_or(ConfigError::NotAnObject)?;
    let mut outbounds = Wiped(parts.remove("outbounds").unwrap_or(Value::Null));
    let list = outbounds.0.as_array_mut().ok_or(ConfigError::NoEntry)?;
    let entry = list
        .iter()
        .position(|outbound| outbound.get("tag").and_then(Value::as_str) == Some(ENTRY_TAG))
        .ok_or(ConfigError::NoEntry)?;
    list[..=entry].rotate_right(1);
    let mut config = Wiped(json!({
        "log": {"loglevel": "none", "access": "none", "error": "none", "dnsLog": false},
        "inbounds": [{
            "tag": INBOUND_TAG,
            "listen": "127.0.0.1",
            "port": inbound.port,
            "protocol": "socks",
            "settings": {
                "auth": "password",
                "accounts": [{"user": inbound.username(), "pass": inbound.password()}],
                "udp": false,
            },
        }],
        "policy": {"levels": levels(&outbounds.0)},
        "routing": {
            "domainStrategy": "AsIs",
            "rules": [{"type": "field", "inboundTag": [INBOUND_TAG], "outboundTag": ENTRY_TAG}],
        },
    }));
    if let Some(root) = config.0.as_object_mut() {
        root.insert(
            "outbounds".to_owned(),
            std::mem::replace(&mut outbounds.0, Value::Null),
        );
    }
    let mut written = Zeroizing::new(Vec::with_capacity(CONFIG_CAPACITY));
    serde_json::to_writer(&mut *written, &config.0).map_err(ConfigError::Write)?;
    let text = String::from_utf8(std::mem::take(&mut *written))
        .map_err(|error| ConfigError::Write(serde_json::Error::io(std::io::Error::other(error))))?;
    Ok(Zeroizing::new(text))
}

/// The idle limit, for every level the node's accounts are on: native SOCKS5 never drops idle
/// connections, and Xray would after 300 s on a level that is not listed.
fn levels(outbounds: &Value) -> Map<String, Value> {
    let mut found = BTreeSet::from([0]);
    note_levels(outbounds, &mut found);
    found
        .into_iter()
        .map(|level| (level.to_string(), json!({"connIdle": IDLE_LIMIT_SECS})))
        .collect()
}

fn note_levels(value: &Value, found: &mut BTreeSet<u32>) {
    match value {
        Value::Object(entries) => {
            for (key, value) in entries {
                match value.as_u64().map(u32::try_from) {
                    Some(Ok(level)) if key == "level" => {
                        found.insert(level);
                    }
                    _ => note_levels(value, found),
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                note_levels(item, found);
            }
        }
        _ => {}
    }
}

/// A JSON value whose strings are wiped when it goes away: it holds UUIDs, passwords, keys.
struct Wiped(Value);

impl Drop for Wiped {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

fn wipe(value: &mut Value) {
    match value {
        Value::String(text) => text.zeroize(),
        Value::Array(items) => items.iter_mut().for_each(wipe),
        Value::Object(entries) => entries.values_mut().for_each(wipe),
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: &str = "525fb543-c4d3-4fc8-8920-448c715c7e6e";
    /// A chain: the entry dials through a second outbound of the fragment.
    const CHAIN: &str = r#"{"outbounds":[{"tag":"hop","protocol":"shadowsocks","settings":{"servers":[{"address":"hop.example","port":8388,"method":"2022-blake3-aes-128-gcm","password":"kDDhDY9rSyZgZKTCwpEV9A=="}]}},{"tag":"proxy","protocol":"vless","settings":{"vnext":[{"address":"node.example","port":443,"users":[{"id":"525fb543-c4d3-4fc8-8920-448c715c7e6e","encryption":"none"}]}]},"proxySettings":{"tag":"hop"}}]}"#;

    fn built(fragment: &str) -> (Value, Inbound) {
        let inbound = Inbound::generate(21080).unwrap();
        let config = build(&Node::from_fragment(fragment), &inbound).unwrap();
        (serde_json::from_str(&config).unwrap(), inbound)
    }

    #[test]
    fn runs_the_node_behind_a_loopback_inbound_and_nothing_else() {
        let (config, inbound) = built(CHAIN);
        assert_eq!(
            config["log"],
            json!({"loglevel": "none", "access": "none", "error": "none", "dnsLog": false})
        );
        let inbounds = config["inbounds"].as_array().unwrap();
        assert_eq!(inbounds.len(), 1);
        assert_eq!(inbounds[0]["protocol"], "socks");
        assert_eq!(inbounds[0]["listen"], "127.0.0.1");
        assert_eq!(inbounds[0]["port"], 21080);
        let settings = &inbounds[0]["settings"];
        assert_eq!(settings["auth"], "password");
        assert_eq!(settings["udp"], false);
        assert_eq!(settings["accounts"][0]["user"], inbound.username());
        assert_eq!(settings["accounts"][0]["pass"], inbound.password());
        assert_eq!(
            config["routing"]["rules"],
            json!([{"type": "field", "inboundTag": ["gateway"], "outboundTag": "proxy"}])
        );
        // The entry first, the rest of the chain after it, nothing added.
        let outbounds = config["outbounds"].as_array().unwrap();
        assert_eq!(outbounds.len(), 2);
        assert_eq!(outbounds[0]["tag"], "proxy");
        assert_eq!(outbounds[0]["settings"]["vnext"][0]["users"][0]["id"], UUID);
        assert_eq!(outbounds[1]["tag"], "hop");
        let mut keys: Vec<&str> = config
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["inbounds", "log", "outbounds", "policy", "routing"]);
    }

    #[test]
    fn idle_connections_stay_open_on_every_level() {
        let (config, _) = built(CHAIN);
        let kept = json!({"connIdle": IDLE_LIMIT_SECS});
        assert_eq!(config["policy"], json!({"levels": {"0": kept}}));

        let (config, _) = built(
            r#"{"outbounds":[
              {"tag":"proxy","protocol":"socks","settings":{"servers":[
                {"address":"exit.example","port":1080,"users":[{"user":"u","pass":"p","level":1}]}]},
                "streamSettings":{"sockopt":{"dialerProxy":"front"}}},
              {"tag":"front","protocol":"shadowsocks","settings":{"address":"f.example",
                "port":8388,"method":"aes-128-gcm","password":"p","level":7}}]}"#,
        );
        assert_eq!(
            config["policy"],
            json!({"levels": {"0": kept, "1": kept, "7": kept}})
        );
    }

    #[test]
    fn every_launch_gets_its_own_credentials() {
        let first = Inbound::generate(1).unwrap();
        let second = Inbound::generate(1).unwrap();
        assert_ne!(first.password(), second.password());
        assert_ne!(first.username(), second.username());
        assert_eq!(first.password().len(), 32);
        let config = first.proxy_config();
        assert_eq!((config.host.as_str(), config.port), ("127.0.0.1", 1));
        assert_eq!(config.auth.unwrap().password.as_str(), first.password());
    }

    #[test]
    fn secrets_never_show_in_debug_output() {
        let inbound = Inbound::generate(21080).unwrap();
        let node = Node::from_fragment(CHAIN);
        let shown = format!("{inbound:?} {node:?} {:?}", inbound.proxy_config());
        assert!(!shown.contains(inbound.password()), "{shown}");
        assert!(!shown.contains(UUID), "{shown}");
    }

    #[test]
    fn refuses_fragments_without_an_entry() {
        let inbound = Inbound::generate(1).unwrap();
        for fragment in [
            "[]",
            "{}",
            "not json",
            r#"{"outbounds":[]}"#,
            r#"{"outbounds":{"tag":"proxy"}}"#,
            r#"{"outbounds":[{"tag":"other","protocol":"vless"}]}"#,
        ] {
            assert!(
                build(&Node::from_fragment(fragment), &inbound).is_err(),
                "{fragment}"
            );
        }
    }
}
