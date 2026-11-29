//! `ss://` links: SIP002 (`ss://base64url(method:password)@host:port/?…#name`, or the method
//! and password percent-encoded in clear, as 2022 ciphers do) and the legacy
//! `ss://base64(method:password@host:port)#name`. Xray runs no SIP003 plugins.

use serde_json::json;

use super::Parsed;
use crate::LinkError;
use crate::fragment::{Fragment, Object, outbound, server};
use crate::text::{decode_base64, decode_base64_text, percent_decode};
use crate::uri::{Link, Query, parse_host, parse_port, split_authority, split_name};

/// Ciphers Xray speaks, by the name it reads.
const METHODS: &[&str] = &[
    "aes-128-gcm",
    "aes-256-gcm",
    "chacha20-poly1305",
    "chacha20-ietf-poly1305",
    "xchacha20-poly1305",
    "xchacha20-ietf-poly1305",
    "2022-blake3-aes-128-gcm",
    "2022-blake3-aes-256-gcm",
    "2022-blake3-chacha20-poly1305",
];

/// The fixed name of a cipher Xray speaks.
pub(crate) fn known_method(method: &str) -> Option<&'static str> {
    let method = method.to_ascii_lowercase();
    METHODS.iter().find(|known| **known == method).copied()
}

pub(super) fn read(rest: &str) -> Result<Parsed, LinkError> {
    let (body, name) = split_name(rest);
    let before_query = body.split_once('?').map_or(body, |(before, _)| before);
    if before_query.contains('@') {
        return read_sip002(rest);
    }
    let query = body
        .split_once('?')
        .map_or_else(Query::default, |(_, query)| Query::parse(query));
    let decoded =
        decode_base64_text(before_query.trim_end_matches('/')).ok_or(LinkError::Malformed)?;
    let (credentials, address) = decoded.rsplit_once('@').ok_or(LinkError::Malformed)?;
    let (method, password) = credentials.split_once(':').ok_or(LinkError::Malformed)?;
    let (host, port) = split_authority(address)?;
    let settings = server(
        &parse_host(host)?,
        parse_port(port.ok_or(LinkError::Port)?)?,
    );
    build(settings, method, password, &query, name)
}

fn read_sip002(rest: &str) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let userinfo = link.userinfo.unwrap_or_default();
    let (method, password) = match userinfo.split_once(':') {
        Some((method, password)) => (percent_decode(method), percent_decode(password)),
        None => {
            let decoded = percent_decode(userinfo);
            let plain = match decoded.contains(':') {
                true => decoded,
                false => decode_base64_text(&decoded).ok_or(LinkError::Malformed)?,
            };
            let (method, password) = plain.split_once(':').ok_or(LinkError::Malformed)?;
            (method.to_owned(), password.to_owned())
        }
    };
    let settings = server(&link.host()?, link.port(None)?);
    build(settings, &method, &password, &link.query, link.name)
}

fn build(
    mut settings: Object,
    method: &str,
    password: &str,
    query: &Query,
    name: Option<String>,
) -> Result<Parsed, LinkError> {
    // obfs-local and v2ray-plugin are separate programs Xray doesn't run.
    query.refuse(&["plugin"])?;
    let method = known_method(method).ok_or_else(|| LinkError::unsupported("method"))?;
    if password.is_empty() {
        return Err(LinkError::Missing("password"));
    }
    check_password(method, password)?;
    settings.insert("method".into(), json!(method));
    settings.insert("password".into(), json!(password));
    Ok(Parsed::Core {
        fragment: Fragment::outbound(outbound("shadowsocks", settings, None)),
        name,
    })
}

/// 2022 ciphers take base64 keys of a fixed size (one per `:`-separated user for EIH).
fn check_password(method: &str, password: &str) -> Result<(), LinkError> {
    let key_bytes = match method {
        "2022-blake3-aes-128-gcm" => 16,
        "2022-blake3-aes-256-gcm" | "2022-blake3-chacha20-poly1305" => 32,
        _ => return Ok(()),
    };
    let is_valid = password
        .split(':')
        .all(|key| decode_base64(key).is_some_and(|key| key.len() == key_bytes));
    if is_valid {
        Ok(())
    } else {
        Err(LinkError::Invalid("password"))
    }
}
