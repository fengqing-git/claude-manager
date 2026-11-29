//! Splits share links (`scheme://userinfo@host:port/path?query#name`) by hand: passwords in
//! the wild hold characters a strict URL parser refuses, and non-special schemes would keep
//! hosts opaque.

use std::num::NonZeroU16;

use cm_model::Host;

use crate::LinkError;
use crate::text::{clean_name, percent_decode};

/// A share link after its `scheme://`.
pub(crate) struct Link<'a> {
    pub(crate) userinfo: Option<&'a str>,
    pub(crate) host: &'a str,
    pub(crate) port: Option<&'a str>,
    pub(crate) query: Query,
    pub(crate) name: Option<String>,
}

impl<'a> Link<'a> {
    pub(crate) fn split(rest: &'a str) -> Result<Self, LinkError> {
        let (body, name) = split_name(rest);
        if body.chars().any(char::is_whitespace) {
            return Err(LinkError::Malformed);
        }
        let (body, query) = match body.split_once('?') {
            Some((body, query)) => (body, Query::parse(query)),
            None => (body, Query::default()),
        };
        // The last `@` separates: passwords may contain `@`, host names never do.
        let (userinfo, address) = match body.rfind('@') {
            Some(at) => (Some(&body[..at]), &body[at + 1..]),
            None => (None, body),
        };
        // A path (`host:443/?sni=…`) carries nothing any of these links use.
        let authority = address
            .split_once('/')
            .map_or(address, |(authority, _)| authority);
        let (host, port) = split_authority(authority)?;
        Ok(Self {
            userinfo,
            host,
            port,
            query,
            name,
        })
    }

    pub(crate) fn host(&self) -> Result<Host, LinkError> {
        parse_host(self.host)
    }

    /// The port, or `default` when the link names none.
    pub(crate) fn port(&self, default: Option<u16>) -> Result<NonZeroU16, LinkError> {
        match self.port {
            Some(text) => parse_port(text),
            None => default.and_then(NonZeroU16::new).ok_or(LinkError::Port),
        }
    }

    /// The whole user info, percent-decoded; `None` when absent or empty.
    pub(crate) fn user(&self) -> Option<String> {
        self.userinfo
            .filter(|info| !info.is_empty())
            .map(percent_decode)
    }

    /// `user:password`, split before decoding so an escaped colon stays in the user name.
    pub(crate) fn user_and_password(&self) -> Option<(String, String)> {
        let (user, password) = self.userinfo?.split_once(':')?;
        Some((percent_decode(user), percent_decode(password)))
    }
}

/// Separates the `#name` and cleans it up.
pub(crate) fn split_name(text: &str) -> (&str, Option<String>) {
    match text.split_once('#') {
        Some((body, name)) => (body, clean_name(&percent_decode(name))),
        None => (text, None),
    }
}

/// `host`, `host:port`, `[v6]` or `[v6]:port`. The port text is returned raw: Hysteria
/// links put port lists there.
pub(crate) fn split_authority(authority: &str) -> Result<(&str, Option<&str>), LinkError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let close = rest.find(']').ok_or(LinkError::Host)?;
        let host = &authority[..close + 2];
        let after = &rest[close + 1..];
        return match after.strip_prefix(':') {
            Some(port) => Ok((host, Some(port))),
            None if after.is_empty() => Ok((host, None)),
            None => Err(LinkError::Host),
        };
    }
    match authority.rsplit_once(':') {
        // An unbracketed IPv6 address can't carry a port unambiguously.
        Some((host, _)) if host.contains(':') => Err(LinkError::Host),
        Some((host, port)) => Ok((host, Some(port))),
        None => Ok((authority, None)),
    }
}

pub(crate) fn parse_host(text: &str) -> Result<Host, LinkError> {
    let decoded = percent_decode(text);
    if decoded.is_empty() || decoded.contains(['@', '/', '?', '#']) {
        return Err(LinkError::Host);
    }
    Host::parse(&decoded).map_err(|_| LinkError::Host)
}

pub(crate) fn parse_port(text: &str) -> Result<NonZeroU16, LinkError> {
    let text = text.trim();
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return Err(LinkError::Port);
    }
    text.parse::<u16>()
        .ok()
        .and_then(NonZeroU16::new)
        .ok_or(LinkError::Port)
}

/// Query parameters, percent-decoded. Lookups ignore case, as v2rayN's do.
#[derive(Default)]
pub(crate) struct Query(Vec<(String, String)>);

impl Query {
    pub(crate) fn parse(text: &str) -> Self {
        let pairs = text
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| match pair.split_once('=') {
                Some((key, value)) => (percent_decode(key), percent_decode(value)),
                None => (percent_decode(pair), String::new()),
            })
            .collect();
        Self(pairs)
    }

    pub(crate) fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self(pairs)
    }

    /// The first non-empty value of `key`.
    pub(crate) fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .filter(|(name, _)| name.eq_ignore_ascii_case(key))
            .map(|(_, value)| value.trim())
            .find(|value| !value.is_empty())
    }

    /// The first of `keys` that has a value.
    pub(crate) fn any(&self, keys: &[&str]) -> Option<&str> {
        keys.iter().find_map(|key| self.get(key))
    }

    /// Refuses a link that sets any of these, naming the first one found.
    pub(crate) fn refuse(&self, keys: &[&str]) -> Result<(), LinkError> {
        match keys.iter().find(|key| self.get(key).is_some()) {
            Some(key) => Err(LinkError::unsupported(key)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_every_part_of_a_link() {
        let link =
            Link::split("p%40ss@word@Example.com:8443/x?sni=a.b&Fp=chrome#My%20Node").unwrap();
        assert_eq!(link.user().as_deref(), Some("p@ss@word"));
        assert_eq!(link.host().unwrap().to_string(), "example.com");
        assert_eq!(link.port(None).unwrap().get(), 8443);
        assert_eq!(link.query.get("fp"), Some("chrome"));
        assert_eq!(link.name.as_deref(), Some("My Node"));
    }

    #[test]
    fn reads_bracketed_ipv6_and_missing_ports() {
        let link = Link::split("u@[2001:db8::1]:443").unwrap();
        assert_eq!(link.host().unwrap().to_string(), "2001:db8::1");
        let link = Link::split("[::1]").unwrap();
        assert!(link.port(None).is_err());
        assert_eq!(link.port(Some(443)).unwrap().get(), 443);
        assert!(Link::split("2001:db8::1:443").is_err());
    }

    #[test]
    fn ports_must_be_plain_numbers_in_range() {
        for bad in ["0", "65536", "-1", "+80", "8o", "", "123456"] {
            assert!(parse_port(bad).is_err(), "{bad}");
        }
        assert_eq!(parse_port("65535").unwrap().get(), 65535);
    }

    #[test]
    fn whitespace_is_allowed_only_in_the_name() {
        assert!(Link::split("u@host:1#a name").is_ok());
        assert!(Link::split("u@ho st:1").is_err());
    }
}
