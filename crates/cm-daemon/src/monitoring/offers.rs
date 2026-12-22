//! The company's proxies in the answer to `POST /v1/monitoring/events` (`docs/monitoring.md`,
//! 「公司管理的代理」), and `POST /v1/monitoring/proxy-applied`. Each entry is a seat this client
//! listed in `present` whose proxy changed since this client last said it applied one. They
//! hold the proxy's address and secrets, so nothing of them is logged or kept beyond use, and
//! a malformed entry never spoils the rest of the answer.

use std::fmt;

use cm_model::ProxyCredentials;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use zeroize::Zeroize;

use super::list;
use crate::hidden_proxy::HiddenProxy;

pub(crate) const APPLIED_PATH: &str = "/v1/monitoring/proxy-applied";
/// No more than the seats a request lists in `present`.
const MAX_ENTRIES: usize = 200;
const MAX_EMAIL: usize = 320;

/// A proxy the company set for a seat, revision `revision`.
pub(crate) struct Offer {
    /// Normalized, as `present` lists it.
    pub(crate) email: String,
    pub(crate) revision: u64,
    /// The kind of problem when it can't be used; never its content.
    pub(crate) proxy: Result<HiddenProxy, &'static str>,
}

impl fmt::Debug for Offer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Offer")
            .field("revision", &self.revision)
            .field("problem", &self.proxy.as_ref().err())
            .finish_non_exhaustive()
    }
}

/// `POST /v1/monitoring/proxy-applied`.
#[derive(Serialize)]
pub(crate) struct Applied<'a> {
    pub(crate) email: &'a str,
    pub(crate) revision: u64,
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(default, borrow)]
    proxies: Option<&'a RawValue>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireEntry {
    email: String,
    revision: u64,
    #[serde(default)]
    proxy: Option<WireSocks>,
    #[serde(default)]
    proxy_link: Option<WireLink>,
}

#[derive(Deserialize)]
struct WireSocks {
    host: String,
    port: u16,
    #[serde(default)]
    username: Option<String>,
    #[serde(default)]
    password: Option<String>,
}

impl Drop for WireSocks {
    fn drop(&mut self) {
        self.host.zeroize();
        self.password.zeroize();
    }
}

#[derive(Deserialize)]
#[serde(transparent)]
struct WireLink(String);

impl Drop for WireLink {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// The offers in an answer (from a server that sends none, nothing). Entries that don't name a
/// seat and a revision are left out; one whose proxy can't be used says why.
pub(crate) fn offers(answer: &[u8]) -> Vec<Offer> {
    let Ok(envelope) = serde_json::from_slice::<Envelope>(answer) else {
        return Vec::new();
    };
    let Some(raw) = envelope.proxies.filter(|raw| raw.get() != "null") else {
        return Vec::new();
    };
    let entries = match serde_json::from_str::<Vec<&RawValue>>(raw.get()) {
        Ok(entries) if entries.len() <= MAX_ENTRIES => entries,
        _ => {
            tracing::warn!("the server's company proxies were not understood");
            return Vec::new();
        }
    };
    entries
        .into_iter()
        .filter_map(|entry| {
            let offer = serde_json::from_str::<WireEntry>(entry.get())
                .ok()
                .and_then(offer);
            if offer.is_none() {
                tracing::warn!("left out a company proxy whose details are invalid");
            }
            offer
        })
        .collect()
}

fn offer(entry: WireEntry) -> Option<Offer> {
    let email = list::normalize(&entry.email);
    let is_valid = !email.is_empty()
        && email.len() <= MAX_EMAIL
        && entry.revision > 0
        && i64::try_from(entry.revision).is_ok();
    if !is_valid {
        return None;
    }
    let proxy = match (&entry.proxy, &entry.proxy_link) {
        (Some(socks), None) => socks_proxy(socks),
        (None, Some(link)) => linked(link),
        _ => Err("shape"),
    };
    Some(Offer {
        email,
        revision: entry.revision,
        proxy,
    })
}

fn socks_proxy(socks: &WireSocks) -> Result<HiddenProxy, &'static str> {
    let credentials = match (&socks.username, &socks.password) {
        (Some(username), Some(password)) => Some(ProxyCredentials {
            username: username.clone(),
            password: SecretString::from(password.clone()),
        }),
        (None, None) => None,
        _ => return Err("credentials"),
    };
    HiddenProxy::new(&socks.host, socks.port, credentials).map_err(|_| "address")
}

/// What a share link or Xray outbound describes, read by `cm-proxy-link` like a link the user
/// pastes.
fn linked(link: &WireLink) -> Result<HiddenProxy, &'static str> {
    let parsed = cm_proxy_link::parse(&link.0).map_err(|error| link_problem(&error))?;
    HiddenProxy::from_link(parsed).map_err(|_| "unusable")
}

fn link_problem(error: &cm_proxy_link::LinkError) -> &'static str {
    use cm_proxy_link::LinkError;
    match error {
        LinkError::Empty => "empty",
        LinkError::TooLong => "too_long",
        LinkError::Malformed => "malformed",
        LinkError::UnsupportedScheme(_) => "unsupported_scheme",
        LinkError::UnsupportedOption(_) | LinkError::SocksServers => "unsupported_option",
        LinkError::Missing(_) => "missing",
        LinkError::Invalid(_) => "invalid",
        LinkError::Credentials => "credentials",
        LinkError::Host => "host",
        LinkError::Port => "port",
        LinkError::Forbidden(_)
        | LinkError::Chain(_)
        | LinkError::TooManyServers
        | LinkError::Environment(_)
        | LinkError::Mask(_) => "forbidden",
        LinkError::Repeated(_) => "repeated",
    }
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret;
    use serde_json::json;

    use super::*;

    const UUID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";

    fn vless() -> String {
        format!(
            "vless://{UUID}@node.example.com:443?encryption=none&security=tls\
             &sni=node.example.com&type=ws&path=%2Fsecret-path#Company"
        )
    }

    fn read(answer: &serde_json::Value) -> Vec<Offer> {
        offers(answer.to_string().as_bytes())
    }

    #[test]
    fn reads_socks5_and_link_offers() {
        let found = read(&json!({
            "accepted": 0,
            "dropped": 0,
            "proxies": [
                {"email": " Seat@Example.com", "revision": 3,
                 "proxy": {"host": "203.0.113.9", "port": 1080, "username": "u", "password": "p"},
                 "proxyLink": null},
                {"email": "other@example.com", "revision": 1, "proxy": null, "proxyLink": vless()},
            ],
        }));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].email, "seat@example.com");
        assert_eq!(found[0].revision, 3);
        let socks = found[0].proxy.as_ref().unwrap();
        assert!(socks.core.is_none());
        assert_eq!(socks.port.get(), 1080);
        assert_eq!(
            socks.credentials.as_ref().unwrap().password.expose_secret(),
            "p"
        );
        let node = found[1].proxy.as_ref().unwrap();
        assert_eq!(node.protocol(), cm_model::ProxyProtocol::Vless);
        assert_eq!(node.host.to_string(), "node.example.com");
        assert!(node.core.as_ref().unwrap().as_json().contains(UUID));
    }

    #[test]
    fn a_socks5_offer_runs_in_xray_only_behind_a_front_node() {
        let exit = json!({"tag": "exit", "protocol": "socks", "settings": {
            "address": "203.0.113.10", "port": 1080, "user": "exit-user", "pass": "exit-pass",
        }});
        let front = json!({"tag": "front", "protocol": "shadowsocks", "settings": {
            "address": "front.example.com", "port": 8388,
            "method": "aes-256-gcm", "password": "front-secret-pass",
        }});
        let mut behind = exit.clone();
        behind["streamSettings"] = json!({"sockopt": {"dialerProxy": "front"}});
        let server = json!({"address": "203.0.113.10", "port": 1080});
        let mut several = behind.clone();
        several["settings"] = json!({"servers": [server, server]});
        let outbounds =
            |outbounds: &[&serde_json::Value]| json!({ "outbounds": outbounds }).to_string();
        let links = [
            "socks5://exit-user:exit-pass@203.0.113.10:1080".to_owned(),
            exit.to_string(),
            outbounds(&[&behind, &front]),
            outbounds(&[&behind]),
            outbounds(&[&exit, &front]),
            outbounds(&[&several, &front]),
        ];
        let entries: Vec<_> = links
            .iter()
            .map(|link| json!({"email": "a@example.com", "revision": 1, "proxyLink": link}))
            .collect();
        let read: Vec<_> = read(&json!({ "proxies": entries }))
            .into_iter()
            .map(|offer| {
                offer
                    .proxy
                    .map(|proxy| (proxy.protocol(), proxy.core.is_some()))
            })
            .collect();
        let socks = cm_model::ProxyProtocol::Socks5;
        assert_eq!(
            read,
            [
                Ok((socks, false)),
                Ok((socks, false)),
                Ok((socks, true)),
                Err("forbidden"),
                Err("forbidden"),
                Err("unsupported_option"),
            ]
        );
    }

    #[test]
    fn unusable_proxies_say_why_without_showing_themselves() {
        let found = read(&json!({"proxies": [
            {"email": "a@example.com", "revision": 1, "proxyLink": "nonsense://secret-value"},
            {"email": "b@example.com", "revision": 1,
             "proxy": {"host": "bad host!", "port": 1080}},
            {"email": "c@example.com", "revision": 1,
             "proxy": {"host": "203.0.113.9", "port": 1080, "username": "u"}},
            {"email": "d@example.com", "revision": 1, "proxyLink": vless(),
             "proxy": {"host": "203.0.113.9", "port": 1080}},
            {"email": "e@example.com", "revision": 1},
        ]}));
        let problems: Vec<_> = found
            .iter()
            .map(|offer| offer.proxy.as_ref().err().copied())
            .collect();
        assert_eq!(
            problems,
            [
                Some("unsupported_scheme"),
                Some("address"),
                Some("credentials"),
                Some("shape"),
                Some("shape"),
            ]
        );
        let shown = format!("{found:?}");
        assert!(
            !shown.contains("secret-value") && !shown.contains("example.com"),
            "{shown}"
        );
    }

    #[test]
    fn entries_without_a_seat_or_revision_are_left_out() {
        let link = vless();
        let found = read(&json!({"proxies": [
            {"email": "", "revision": 1, "proxyLink": link},
            {"email": "a@example.com", "revision": 0, "proxyLink": link},
            {"email": "a@example.com", "revision": -1, "proxyLink": link},
            {"email": "a@example.com", "revision": u64::MAX, "proxyLink": link},
            {"email": "a@example.com", "revision": "2", "proxyLink": link},
            {"email": "x".repeat(400), "revision": 1, "proxyLink": link},
            "not an entry",
            {"email": "a@example.com", "revision": 2, "proxyLink": link},
        ]}));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].revision, 2);
    }

    #[test]
    fn answers_without_offers_have_none() {
        assert!(read(&json!({"accepted": 1, "dropped": 0})).is_empty());
        assert!(read(&json!({"proxies": null})).is_empty());
        assert!(read(&json!({"proxies": {"email": "a@example.com"}})).is_empty());
        let many: Vec<_> = (0..=MAX_ENTRIES)
            .map(|index| json!({"email": format!("{index}@example.com"), "revision": 1}))
            .collect();
        assert!(read(&json!({ "proxies": many })).is_empty());
        assert!(offers(b"not json").is_empty());
    }

    #[test]
    fn acknowledgments_have_the_documented_shape() {
        let applied = Applied {
            email: "seat@example.com",
            revision: 4,
        };
        assert_eq!(
            serde_json::to_value(&applied).unwrap(),
            json!({"email": "seat@example.com", "revision": 4})
        );
    }
}
