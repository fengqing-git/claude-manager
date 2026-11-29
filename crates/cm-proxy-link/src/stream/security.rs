//! `tlsSettings` and `realitySettings` from the link parameters of the XTLS share-link
//! standard: `security`, `sni`, `fp`, `alpn`, `ech`, `pcs`, `vcn`, `pbk`, `sid`, `spx`, `pqv`.

use serde_json::{Map, Value, json};

use crate::LinkError;
use crate::fragment::{Object, put};
use crate::text::{decode_base64, split_list};
use crate::uri::Query;

/// Xray's preset uTLS fingerprints; versioned ones are spelled `hello…`.
const FINGERPRINTS: &[&str] = &[
    "chrome",
    "firefox",
    "safari",
    "ios",
    "android",
    "edge",
    "360",
    "qq",
    "random",
    "randomized",
    "randomizednoalpn",
    "unsafe",
];

const MLDSA65_PUBLIC_KEY_BYTES: usize = 1952;

const INSECURE_KEYS: &[&str] = &["allowInsecure", "insecure", "allow_insecure"];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Security {
    None,
    Tls,
}

/// The security layer a link asks for: `("tls", tlsSettings)` or
/// `("reality", realitySettings)`, or `None` for a plain connection.
pub(crate) fn from_query(
    query: &Query,
    default: Security,
    network: &str,
) -> Result<Option<(&'static str, Value)>, LinkError> {
    let security = match query
        .get("security")
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        None => default,
        Some("none") => Security::None,
        Some("tls") => Security::Tls,
        Some("reality") => {
            // Xray runs REALITY over RAW, XHTTP and gRPC only.
            if !matches!(network, "raw" | "xhttp" | "grpc") {
                return Err(LinkError::unsupported("security"));
            }
            return Ok(Some(("reality", reality(query)?)));
        }
        Some(_) => return Err(LinkError::unsupported("security")),
    };
    match security {
        Security::None => Ok(None),
        Security::Tls => Ok(Some(("tls", tls(query, true)?))),
    }
}

/// `tlsSettings`. Xray 26 has no `allowInsecure`: a link that asks to skip verification is
/// refused, unless it also pins the certificate (`pcs`, Hysteria's `pinSHA256`) or names
/// another one to verify (`vcn`), which is what such links really rely on.
pub(crate) fn tls(query: &Query, has_fingerprint: bool) -> Result<Value, LinkError> {
    let is_pinned = query.any(&["pcs", "pinSHA256", "vcn"]).is_some();
    let wants_insecure = INSECURE_KEYS
        .iter()
        .filter_map(|key| query.get(key))
        .any(|value| matches!(value.to_ascii_lowercase().as_str(), "1" | "true"));
    if wants_insecure && !is_pinned {
        return Err(LinkError::unsupported("allowInsecure"));
    }
    let mut tls = Map::new();
    put(
        &mut tls,
        "serverName",
        server_name(query).map(|name| json!(name)),
    );
    if has_fingerprint {
        put(&mut tls, "fingerprint", fingerprint(query)?);
    }
    if let Some(alpn) = query.get("alpn") {
        tls.insert("alpn".into(), json!(split_list(alpn)));
    }
    if let Some(config) = query.get("ech") {
        tls.insert("echConfigList".into(), json!(ech(config)?));
    }
    if let Some(pins) = query.any(&["pcs", "pinSHA256"]) {
        tls.insert(
            "pinnedPeerCertSha256".into(),
            json!(pinned_certificates(pins)?),
        );
    }
    if let Some(names) = query.get("vcn") {
        tls.insert(
            "verifyPeerCertByName".into(),
            json!(split_list(names).join(",")),
        );
    }
    Ok(Value::Object(tls))
}

fn reality(query: &Query) -> Result<Value, LinkError> {
    let mut reality = Map::new();
    put(
        &mut reality,
        "serverName",
        query.get("sni").map(|name| json!(name)),
    );
    put(&mut reality, "fingerprint", fingerprint(query)?);
    let public_key = query.get("pbk").ok_or(LinkError::Missing("pbk"))?;
    if !decode_base64(public_key).is_some_and(|key| key.len() == 32) {
        return Err(LinkError::Invalid("pbk"));
    }
    // Xray 26 calls the public key `password` (`publicKey` still reads).
    reality.insert("password".into(), json!(public_key));
    if let Some(short_id) = query.get("sid") {
        let is_short_id = short_id.len() <= 16
            && short_id.len() % 2 == 0
            && short_id.bytes().all(|b| b.is_ascii_hexdigit());
        if !is_short_id {
            return Err(LinkError::Invalid("sid"));
        }
        reality.insert("shortId".into(), json!(short_id));
    }
    if let Some(spider) = query.get("spx") {
        if !spider.starts_with('/') {
            return Err(LinkError::Invalid("spx"));
        }
        reality.insert("spiderX".into(), json!(spider));
    }
    if let Some(key) = query.get("pqv") {
        if !decode_base64(key).is_some_and(|key| key.len() == MLDSA65_PUBLIC_KEY_BYTES) {
            return Err(LinkError::Invalid("pqv"));
        }
        reality.insert("mldsa65Verify".into(), json!(key));
    }
    Ok(Value::Object(reality))
}

/// `sni` (Trojan links say `peer`), or else the HTTP host of a WebSocket, HTTPUpgrade,
/// XHTTP or RAW-HTTP transport, as v2rayN does: CDN links put an IP in the address and the
/// domain there.
fn server_name(query: &Query) -> Option<&str> {
    if let Some(name) = query.any(&["sni", "peer"]) {
        return Some(name);
    }
    let network = query.get("type")?.to_ascii_lowercase();
    let has_http_host = match network.as_str() {
        "ws" | "websocket" | "httpupgrade" | "xhttp" | "splithttp" => true,
        "tcp" | "raw" => query
            .get("headerType")
            .is_some_and(|header| header.eq_ignore_ascii_case("http")),
        _ => false,
    };
    if !has_http_host {
        return None;
    }
    split_list(query.get("host")?).first().copied()
}

fn fingerprint(query: &Query) -> Result<Option<Value>, LinkError> {
    let Some(fingerprint) = query.get("fp") else {
        return Ok(None);
    };
    let fingerprint = fingerprint.to_ascii_lowercase();
    if fingerprint == "none" {
        return Ok(None);
    }
    let is_versioned = fingerprint.starts_with("hello")
        && fingerprint.len() <= 32
        && fingerprint
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if is_versioned || FINGERPRINTS.contains(&fingerprint.as_str()) {
        Ok(Some(json!(fingerprint)))
    } else {
        Err(LinkError::unsupported("fp"))
    }
}

/// An ECHConfigList in base64. Xray can also fetch one over DNS-over-HTTPS, which would
/// reach a resolver directly from this machine, so that form is refused.
fn ech(config: &str) -> Result<String, LinkError> {
    if config.contains("://") {
        return Err(LinkError::unsupported("ech"));
    }
    match decode_base64(config) {
        Some(_) => Ok(config.to_owned()),
        None => Err(LinkError::Invalid("ech")),
    }
}

/// SHA-256 certificate hashes in hex, colons allowed, comma-separated.
fn pinned_certificates(text: &str) -> Result<String, LinkError> {
    let hashes = split_list(text)
        .into_iter()
        .map(|hash| {
            let hex: String = hash.chars().filter(|c| *c != ':').collect();
            let is_hash = hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit());
            is_hash
                .then(|| hex.to_ascii_lowercase())
                .ok_or(LinkError::Invalid("pcs"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if hashes.is_empty() {
        return Err(LinkError::Invalid("pcs"));
    }
    Ok(hashes.join(","))
}

/// Whether a stream's security layer encrypts: TLS or REALITY.
pub(crate) fn is_encrypted(stream: Option<&Object>) -> bool {
    stream
        .and_then(|stream| stream.get("security"))
        .and_then(Value::as_str)
        .is_some_and(|security| matches!(security, "tls" | "reality"))
}
