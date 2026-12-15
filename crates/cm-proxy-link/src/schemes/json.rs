//! Pasted Xray JSON: one outbound, or `{"outbounds": [...]}`. Tags are rewritten: the entry
//! becomes [`ENTRY_TAG`], the hops it dials through (`sockopt.dialerProxy`) `proxy-1`,
//! `proxy-2`, ….

use serde_json::{Map, Value, json};

use super::{Parsed, Socks};
use crate::error::{CONFIG_KEYS, known_name};
use crate::fragment::{Fragment, Object};
use crate::text::clean_name;
use crate::uri::{parse_host, parse_port};
use crate::{ENTRY_TAG, LinkError, names, node};

/// Keys a plain SOCKS outbound may have and still be dialed natively.
const NATIVE_SOCKS_KEYS: &[&str] = &["protocol", "tag", "settings"];
const NATIVE_SOCKS_SETTINGS: &[&str] = &["address", "port", "user", "pass", "servers"];
const NATIVE_SOCKS_SERVER: &[&str] = &["address", "port", "users"];

pub(super) fn read(text: &str) -> Result<Parsed, LinkError> {
    // An outbound copied out of a list often brings its comma along.
    let text = text.strip_suffix(',').unwrap_or(text).trim_end();
    // serde_json's messages quote the offending value, which may be a secret.
    let value: Value = serde_json::from_str(text).map_err(|_| LinkError::Malformed)?;
    let Value::Object(object) = names::normalize(value)? else {
        return Err(LinkError::Malformed);
    };
    let mut outbounds = if object.contains_key("protocol") {
        vec![object]
    } else {
        split_fragment(object)?
    };
    for outbound in &mut outbounds {
        move_proxy_settings(outbound)?;
    }
    let entry = entry_index(&outbounds)?;
    let name = outbounds[entry]
        .get("tag")
        .and_then(Value::as_str)
        .filter(|tag| *tag != ENTRY_TAG)
        .and_then(clean_name);
    if outbounds.len() == 1 && node::protocol(&outbounds[0]) == "socks" {
        return native_socks(&outbounds[0], name);
    }
    retag(&mut outbounds, entry)?;
    let fragment = Fragment {
        outbounds: outbounds.into_iter().map(Value::Object).collect(),
    };
    Ok(Parsed::Core { fragment, name })
}

fn split_fragment(mut object: Object) -> Result<Vec<Object>, LinkError> {
    if let Some(key) = object.keys().find(|key| *key != "outbounds") {
        return Err(LinkError::UnsupportedOption(known_name(key, CONFIG_KEYS)));
    }
    let Some(Value::Array(items)) = object.remove("outbounds") else {
        return Err(LinkError::Missing("outbound"));
    };
    let outbounds = items
        .into_iter()
        .map(|item| match item {
            Value::Object(outbound) => Ok(outbound),
            _ => Err(LinkError::Malformed),
        })
        .collect::<Result<Vec<_>, _>>()?;
    if outbounds.is_empty() {
        return Err(LinkError::Missing("outbound"));
    }
    Ok(outbounds)
}

/// Xray dropped `proxySettings` for `streamSettings.sockopt.dialerProxy`; older configs are
/// moved over.
fn move_proxy_settings(outbound: &mut Object) -> Result<(), LinkError> {
    let Some(proxy) = outbound.remove("proxySettings") else {
        return Ok(());
    };
    let tag = proxy
        .get("tag")
        .and_then(Value::as_str)
        .filter(|tag| !tag.is_empty())
        .ok_or(LinkError::Invalid("proxySettings"))?
        .to_owned();
    if node::next_hop(outbound)?.is_some() {
        return Err(LinkError::forbidden("two next hops"));
    }
    node::set_next_hop(outbound, &tag);
    Ok(())
}

fn tag(outbound: &Object) -> Option<&str> {
    outbound.get("tag").and_then(Value::as_str)
}

/// The outbound tagged [`ENTRY_TAG`], or else the only one no other goes through.
fn entry_index(outbounds: &[Object]) -> Result<usize, LinkError> {
    if let Some(index) = outbounds
        .iter()
        .position(|outbound| tag(outbound) == Some(ENTRY_TAG))
    {
        return Ok(index);
    }
    let hops = outbounds
        .iter()
        .map(node::next_hop)
        .collect::<Result<Vec<_>, _>>()?;
    let mut roots = outbounds
        .iter()
        .enumerate()
        .filter(|(_, outbound)| tag(outbound).is_none_or(|tag| !hops.contains(&Some(tag))));
    match (roots.next(), roots.next()) {
        (Some((index, _)), None) => Ok(index),
        (None, _) => Err(LinkError::forbidden("hop loop")),
        (Some(_), Some(_)) => Err(LinkError::forbidden("more than one proxy")),
    }
}

/// Renames the entry and the hops it goes through; anything else is left for validation to
/// refuse.
fn retag(outbounds: &mut [Object], entry: usize) -> Result<(), LinkError> {
    let old_tags: Vec<Option<String>> = outbounds
        .iter()
        .map(|outbound| tag(outbound).map(str::to_owned))
        .collect();
    let mut order = vec![entry];
    let mut current = entry;
    while let Some(next) = node::next_hop(&outbounds[current])? {
        let mut matches = old_tags
            .iter()
            .enumerate()
            .filter(|(_, tag)| tag.as_deref() == Some(next));
        let (index, _) = matches
            .next()
            .ok_or_else(|| LinkError::forbidden("hop outside the fragment"))?;
        if matches.next().is_some() {
            return Err(LinkError::forbidden("duplicate tag"));
        }
        if order.contains(&index) {
            return Err(LinkError::forbidden("hop loop"));
        }
        order.push(index);
        current = index;
    }
    if order.len() != outbounds.len() {
        return Err(LinkError::forbidden("unused outbound"));
    }
    for (position, index) in order.iter().enumerate() {
        let tag = match position {
            0 => ENTRY_TAG.to_owned(),
            hop => format!("{ENTRY_TAG}-{hop}"),
        };
        outbounds[*index].insert("tag".into(), json!(tag));
        if position + 1 < order.len() {
            node::set_next_hop(
                &mut outbounds[*index],
                &format!("{ENTRY_TAG}-{}", position + 1),
            );
        }
    }
    Ok(())
}

/// A plain SOCKS outbound becomes a native proxy; anything more needs Xray, which a SOCKS
/// entry never gets.
fn native_socks(outbound: &Object, name: Option<String>) -> Result<Parsed, LinkError> {
    if let Some(key) = outbound
        .keys()
        .find(|key| !NATIVE_SOCKS_KEYS.contains(&key.as_str()))
    {
        return Err(LinkError::UnsupportedOption(known_name(
            key,
            &["streamSettings", "mux", "sendThrough"],
        )));
    }
    let settings = node::settings(outbound).ok_or(LinkError::Missing("settings"))?;
    let unknown = |object: &Map<String, Value>, allowed: &[&str]| {
        object.keys().any(|key| !allowed.contains(&key.as_str()))
    };
    if unknown(settings, NATIVE_SOCKS_SETTINGS) {
        return Err(LinkError::unsupported("socks settings"));
    }
    let server = node::server_settings(outbound).ok_or(LinkError::Missing("server"))?;
    let has_servers = settings.contains_key("servers");
    let server_count = settings
        .get("servers")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    if has_servers && (server_count != 1 || unknown(server, NATIVE_SOCKS_SERVER)) {
        return Err(LinkError::unsupported("socks settings"));
    }
    let host = parse_host(
        server
            .get("address")
            .and_then(Value::as_str)
            .ok_or(LinkError::Host)?,
    )?;
    let port = server
        .get("port")
        .and_then(Value::as_u64)
        .map(|port| port.to_string())
        .ok_or(LinkError::Port)?;
    let port = parse_port(&port)?;
    let credentials = socks_credentials(server)?;
    Ok(Parsed::Socks(Socks {
        host,
        port,
        credentials,
        name,
    }))
}

/// `user`/`pass` (flat) or the first of `users`.
fn socks_credentials(
    server: &Map<String, Value>,
) -> Result<Option<cm_model::ProxyCredentials>, LinkError> {
    let account = match server.get("users").and_then(Value::as_array) {
        Some(users) if users.len() > 1 => return Err(LinkError::unsupported("users")),
        Some(users) => users.first().and_then(Value::as_object),
        None => Some(server),
    };
    let text = |key: &str| {
        account
            .and_then(|account| account.get(key))
            .and_then(Value::as_str)
    };
    match (text("user"), text("pass")) {
        (None, None) => Ok(None),
        (Some(username), Some(password)) => {
            let credentials = cm_model::ProxyCredentials {
                username: username.to_owned(),
                password: password.to_owned().into(),
            };
            credentials.validate().map_err(|_| LinkError::Credentials)?;
            Ok(Some(credentials))
        }
        _ => Err(LinkError::Credentials),
    }
}
