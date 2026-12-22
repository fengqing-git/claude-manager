use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::num::NonZeroU16;

use jiff::Timestamp;
use secrecy::{ExposeSecret, SecretString};
use serde::de::{self, Unexpected, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::id::ProxyId;
use crate::name::ProxyName;
use crate::validation::{CredentialsProblem, HostProblem, ValidationError};

const MAX_DOMAIN_LEN: usize = 253;
const MAX_LABEL_LEN: usize = 63;
const MAX_CREDENTIAL_BYTES: usize = 255;

/// The protocol a proxy server speaks. Anything but SOCKS5 runs through the bundled Xray-core,
/// and so does a SOCKS5 server that is reached through another one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ProxyProtocol {
    #[default]
    Socks5,
    Http,
    Shadowsocks,
    Vmess,
    Vless,
    Trojan,
    Hysteria2,
    Wireguard,
}

impl ProxyProtocol {
    /// Whether the network gateway speaks this protocol itself. That alone never says how to
    /// dial a proxy: a SOCKS5 server behind a front node runs in the proxy engine too.
    pub fn is_native(self) -> bool {
        matches!(self, Self::Socks5)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Socks5 => "socks5",
            Self::Http => "http",
            Self::Shadowsocks => "shadowsocks",
            Self::Vmess => "vmess",
            Self::Vless => "vless",
            Self::Trojan => "trojan",
            Self::Hysteria2 => "hysteria2",
            Self::Wireguard => "wireguard",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "socks5" => Self::Socks5,
            "http" => Self::Http,
            "shadowsocks" => Self::Shadowsocks,
            "vmess" => Self::Vmess,
            "vless" => Self::Vless,
            "trojan" => Self::Trojan,
            "hysteria2" => Self::Hysteria2,
            "wireguard" => Self::Wireguard,
            _ => return None,
        })
    }
}

/// A proxy server. Credentials and protocol secrets live in the Keychain, never here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Proxy {
    pub id: ProxyId,
    pub name: ProxyName,
    pub host: Host,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub port: NonZeroU16,
    pub has_credentials: bool,
    /// Older records and peers predate protocols: they are SOCKS5.
    #[serde(default)]
    pub protocol: ProxyProtocol,
    /// A short, secret-free description of the transport, such as "REALITY · TCP". A SOCKS5
    /// server has one only when a front node was pasted with it.
    #[serde(default)]
    pub detail: Option<String>,
    /// The saved proxy that connections to this one go through first. Never a hidden one, and
    /// a hidden proxy has none.
    #[serde(default)]
    pub front_id: Option<ProxyId>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl Proxy {
    /// Longest [`Proxy::detail`], in characters.
    pub const MAX_DETAIL_CHARS: usize = 64;

    /// Whether `detail` may describe a proxy: short, single-line text.
    pub fn is_valid_detail(detail: &str) -> bool {
        let count = detail.chars().count();
        (1..=Self::MAX_DETAIL_CHARS).contains(&count)
            && !detail.chars().any(char::is_control)
            && detail.trim() == detail
    }
}

/// Where a proxy lives: a host name (stored in its ASCII form) or an IP address.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(try_from = "String", into = "String")]
pub enum Host {
    Domain(String),
    Ipv4(Ipv4Addr),
    Ipv6(Ipv6Addr),
}

impl Host {
    /// Accepts an IPv4 address, an IPv6 address (bracketed or not), or a host name.
    /// Internationalized names are converted to their ASCII (punycode) form.
    pub fn parse(input: &str) -> Result<Self, ValidationError> {
        let text = input.trim();
        let invalid = |problem| ValidationError::Host {
            host: text.chars().take(MAX_DOMAIN_LEN).collect(),
            problem,
        };
        if text.is_empty() {
            return Err(invalid(HostProblem::Empty));
        }
        if let Some(inner) = text
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            return inner
                .parse()
                .map(Self::Ipv6)
                .map_err(|source| invalid(HostProblem::Ipv6(source)));
        }
        if let Ok(address) = text.parse::<Ipv4Addr>() {
            return Ok(Self::Ipv4(address));
        }
        if let Ok(address) = text.parse::<Ipv6Addr>() {
            return Ok(Self::Ipv6(address));
        }
        // A trailing root dot is accepted and dropped; strict IDNA would reject it.
        let name = text.strip_suffix('.').unwrap_or(text);
        let domain = idna::domain_to_ascii_strict(name)
            .map_err(|source| invalid(HostProblem::Idna(source)))?;
        check_domain(&domain).map_err(invalid)?;
        Ok(Self::Domain(domain))
    }
}

fn check_domain(domain: &str) -> Result<(), HostProblem> {
    if domain.is_empty() {
        return Err(HostProblem::Empty);
    }
    if domain.len() > MAX_DOMAIN_LEN {
        return Err(HostProblem::TooLong);
    }
    let is_valid_label = |label: &str| {
        (1..=MAX_LABEL_LEN).contains(&label.len())
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    if !domain.split('.').all(is_valid_label) {
        return Err(HostProblem::Label);
    }
    // A numeric last label would make "1.2.3" look like a shorthand IPv4 address.
    let top_level = domain.rsplit('.').next().unwrap_or(domain);
    if top_level.bytes().all(|b| b.is_ascii_digit()) {
        return Err(HostProblem::NumericTopLevel);
    }
    Ok(())
}

impl TryFrom<String> for Host {
    type Error = ValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Host> for String {
    fn from(host: Host) -> Self {
        host.to_string()
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(name) => f.write_str(name),
            Self::Ipv4(address) => fmt::Display::fmt(address, f),
            Self::Ipv6(address) => fmt::Display::fmt(address, f),
        }
    }
}

/// Formats `host:port`, bracketing IPv6 addresses.
pub fn authority(host: &Host, port: NonZeroU16) -> String {
    match host {
        Host::Ipv6(address) => format!("[{address}]:{port}"),
        other => format!("{other}:{port}"),
    }
}

/// SOCKS5 user name and password (RFC 1929). Kept in memory only; stored in the Keychain.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ProxyCredentials {
    pub username: String,
    /// Serialized in clear only to travel from a client to the daemon over the private socket.
    #[serde(serialize_with = "expose_password", deserialize_with = "password")]
    #[cfg_attr(feature = "ts", ts(type = "string"))]
    pub password: SecretString,
}

impl ProxyCredentials {
    pub fn validate(&self) -> Result<(), ValidationError> {
        let allowed = 1..=MAX_CREDENTIAL_BYTES;
        if !allowed.contains(&self.username.len()) {
            return Err(ValidationError::Credentials(
                CredentialsProblem::UsernameLength,
            ));
        }
        if !allowed.contains(&self.password.expose_secret().len()) {
            return Err(ValidationError::Credentials(
                CredentialsProblem::PasswordLength,
            ));
        }
        Ok(())
    }
}

fn expose_password<S: Serializer>(
    password: &SecretString,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(password.expose_secret())
}

/// serde's own type errors quote the offending value, and decoding errors travel back to
/// clients and into logs, so a password of the wrong type is refused without repeating it.
/// `deserialize_any` lets the visitor see every kind of value: asked for a string, serde_json
/// would describe a number itself, value included.
fn password<'de, D: Deserializer<'de>>(deserializer: D) -> Result<SecretString, D::Error> {
    deserializer.deserialize_any(PasswordVisitor)
}

struct PasswordVisitor;

impl PasswordVisitor {
    fn refuse<E: de::Error>(&self) -> Result<SecretString, E> {
        Err(E::invalid_type(
            Unexpected::Other("a value that is not text"),
            self,
        ))
    }
}

impl Visitor<'_> for PasswordVisitor {
    type Value = SecretString;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the password as a string")
    }

    fn visit_str<E: de::Error>(self, value: &str) -> Result<SecretString, E> {
        Ok(SecretString::from(value))
    }

    fn visit_string<E: de::Error>(self, value: String) -> Result<SecretString, E> {
        Ok(SecretString::from(value))
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> Result<SecretString, E> {
        self.refuse()
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> Result<SecretString, E> {
        self.refuse()
    }

    fn visit_i128<E: de::Error>(self, _: i128) -> Result<SecretString, E> {
        self.refuse()
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> Result<SecretString, E> {
        self.refuse()
    }

    fn visit_u128<E: de::Error>(self, _: u128) -> Result<SecretString, E> {
        self.refuse()
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> Result<SecretString, E> {
        self.refuse()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn domain(text: &str) -> Host {
        Host::Domain(text.to_owned())
    }

    #[test]
    fn parses_addresses_and_host_names() {
        assert_eq!(
            Host::parse("127.0.0.1").unwrap(),
            Host::Ipv4(Ipv4Addr::LOCALHOST)
        );
        assert_eq!(Host::parse("::1").unwrap(), Host::Ipv6(Ipv6Addr::LOCALHOST));
        assert_eq!(
            Host::parse("[::1]").unwrap(),
            Host::Ipv6(Ipv6Addr::LOCALHOST)
        );
        assert_eq!(
            Host::parse("Proxy.Example.COM.").unwrap(),
            domain("proxy.example.com")
        );
        assert_eq!(Host::parse("proxy").unwrap(), domain("proxy"));
        assert_eq!(Host::parse("例え.jp").unwrap(), domain("xn--r8jz45g.jp"));
    }

    #[test]
    fn rejects_malformed_hosts() {
        for input in [
            "",
            "1.2.3",
            "999.1.1.1",
            "[1.2.3.4]",
            "a..b",
            "-a.com",
            "a-.com",
            "under_score.com",
            "space here.com",
            "fe80::1%en0",
            "http://example.com",
            "example.com:1080",
        ] {
            assert!(Host::parse(input).is_err(), "{input:?}");
        }
        assert!(Host::parse(&format!("{}.com", "a".repeat(64))).is_err());
        assert!(Host::parse(&["a"; 130].join(".")).is_err());
    }

    #[test]
    fn authority_brackets_ipv6() {
        let port = NonZeroU16::new(1080).unwrap();
        assert_eq!(authority(&Host::parse("::1").unwrap(), port), "[::1]:1080");
        assert_eq!(authority(&domain("example.com"), port), "example.com:1080");
    }

    #[test]
    fn credentials_follow_socks5_limits() {
        let credentials = |username: &str, password: &str| ProxyCredentials {
            username: username.to_owned(),
            password: password.into(),
        };
        assert!(credentials("user", "secret").validate().is_ok());
        assert!(credentials("", "secret").validate().is_err());
        assert!(credentials("user", "").validate().is_err());
        assert!(credentials(&"u".repeat(256), "secret").validate().is_err());
        let debug = format!("{:?}", credentials("user", "secret"));
        assert!(!debug.contains("secret"), "{debug}");
    }

    #[test]
    fn protocols_round_trip_through_their_names() {
        for protocol in [
            ProxyProtocol::Socks5,
            ProxyProtocol::Http,
            ProxyProtocol::Shadowsocks,
            ProxyProtocol::Vmess,
            ProxyProtocol::Vless,
            ProxyProtocol::Trojan,
            ProxyProtocol::Hysteria2,
            ProxyProtocol::Wireguard,
        ] {
            assert_eq!(ProxyProtocol::parse(protocol.as_str()), Some(protocol));
            assert_eq!(
                serde_json::to_value(protocol).unwrap(),
                serde_json::json!(protocol.as_str())
            );
            assert_eq!(protocol.is_native(), protocol == ProxyProtocol::Socks5);
        }
        assert_eq!(ProxyProtocol::parse("naive"), None);
        assert_eq!(ProxyProtocol::parse("tuic"), None);
        assert_eq!(ProxyProtocol::parse("SOCKS5"), None);
    }

    #[test]
    fn details_are_short_single_lines() {
        assert!(Proxy::is_valid_detail("REALITY · TCP"));
        assert!(Proxy::is_valid_detail(&"é".repeat(Proxy::MAX_DETAIL_CHARS)));
        for detail in ["", " TLS", "TLS ", "TLS\nWebSocket", "a\u{7}"] {
            assert!(!Proxy::is_valid_detail(detail), "{detail:?}");
        }
        assert!(!Proxy::is_valid_detail(
            &"a".repeat(Proxy::MAX_DETAIL_CHARS + 1)
        ));
    }

    #[test]
    fn records_from_before_protocols_are_socks5() {
        let proxy: Proxy = serde_json::from_value(serde_json::json!({
            "id": ProxyId::generate(),
            "name": "tokyo",
            "host": "proxy.example.com",
            "port": 1080,
            "hasCredentials": false,
            "createdAt": "2026-01-01T00:00:00Z",
            "updatedAt": "2026-01-01T00:00:00Z",
        }))
        .unwrap();
        assert_eq!(proxy.protocol, ProxyProtocol::Socks5);
        assert_eq!(proxy.detail, None);
    }

    #[test]
    fn decoding_errors_never_quote_the_password() {
        for password in [
            "8675309123",
            "-8675309123",
            "8675309.123",
            "true",
            "184467440737095516160",
        ] {
            let json = format!(r#"{{"username":"user","password":{password}}}"#);
            let error = serde_json::from_str::<ProxyCredentials>(&json)
                .unwrap_err()
                .to_string();
            let digits: String = password.chars().filter(char::is_ascii_digit).collect();
            assert!(
                !error.contains(password) && (digits.is_empty() || !error.contains(&digits)),
                "{error}"
            );
        }
        let decoded: ProxyCredentials =
            serde_json::from_str(r#"{"username":"user","password":"p@ss"}"#).unwrap();
        assert_eq!(decoded.password.expose_secret(), "p@ss");
    }

    proptest! {
        #[test]
        fn parsed_hosts_round_trip(input in "[a-z0-9.:\\-\\[\\]]{0,40}|[a-z]{1,10}(\\.[a-z0-9-]{1,10}){0,3}") {
            if let Ok(host) = Host::parse(&input) {
                let text = host.to_string();
                prop_assert_eq!(Host::parse(&text).unwrap(), host.clone());
                if let Host::Domain(name) = &host {
                    prop_assert!(name.len() <= MAX_DOMAIN_LEN);
                    prop_assert!(name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.'));
                }
            }
        }

        #[test]
        fn every_ipv4_address_parses(octets in any::<[u8; 4]>()) {
            let address = Ipv4Addr::from(octets);
            prop_assert_eq!(Host::parse(&address.to_string()).unwrap(), Host::Ipv4(address));
        }
    }
}
