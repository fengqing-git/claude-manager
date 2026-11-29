//! One reader per family of links. Each turns its input into an Xray fragment (or native
//! SOCKS5 settings); validation and the summary happen once, in [`crate::parse`].

use std::num::NonZeroU16;

use cm_model::{Host, ProxyCredentials};

use crate::LinkError;
use crate::fragment::Fragment;

mod http;
mod hysteria;
mod json;
pub(crate) mod shadowsocks;
mod socks;
mod trojan;
mod vless;
mod vmess;
mod wireguard;

pub(crate) enum Parsed {
    Socks(Socks),
    Core {
        fragment: Fragment,
        name: Option<String>,
    },
}

pub(crate) struct Socks {
    pub(crate) host: Host,
    pub(crate) port: NonZeroU16,
    pub(crate) credentials: Option<ProxyCredentials>,
    pub(crate) name: Option<String>,
}

pub(crate) fn read(text: &str) -> Result<Parsed, LinkError> {
    if text.starts_with('{') {
        return json::read(text);
    }
    if wireguard::is_profile(text) {
        return wireguard::read_profile(text);
    }
    let Some((scheme, rest)) = text.split_once("://") else {
        return socks::read_bare(text);
    };
    let is_scheme = (1..=16).contains(&scheme.len())
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !is_scheme {
        return Err(LinkError::Malformed);
    }
    let scheme = scheme.to_ascii_lowercase();
    match scheme.as_str() {
        "socks5" | "socks5h" | "socks" => socks::read(rest),
        "http" | "https" => http::read(rest, scheme == "https"),
        "vless" => vless::read(rest),
        "vmess" => vmess::read(rest),
        "trojan" => trojan::read(rest),
        "ss" => shadowsocks::read(rest),
        "hysteria2" | "hy2" => hysteria::read(rest),
        "wireguard" | "wg" => wireguard::read_link(rest),
        _ => Err(LinkError::UnsupportedScheme(scheme)),
    }
}
