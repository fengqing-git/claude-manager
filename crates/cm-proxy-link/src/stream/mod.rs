//! Xray `streamSettings` from a share link: transport, security layer and final masks.

use serde_json::{Map, Value, json};

use crate::LinkError;
use crate::fragment::put;
use crate::uri::Query;

pub(crate) mod network;
pub(crate) mod security;

pub(crate) use security::Security;

/// The link's stream settings, or `None` for plain RAW without security.
pub(crate) fn from_query(query: &Query, default: Security) -> Result<Option<Value>, LinkError> {
    let network = network::from_query(query)?;
    let security = security::from_query(query, default, network.name)?;
    let finalmask = match final_mask(query)? {
        Some(finalmask) => Some(finalmask),
        None if !network.masks.is_empty() => Some(json!({ "udp": network.masks })),
        None => None,
    };
    let is_plain = network.name == "raw" && network.settings.is_none();
    if is_plain && security.is_none() && finalmask.is_none() {
        return Ok(None);
    }
    let mut stream = Map::new();
    stream.insert("network".into(), json!(network.name));
    let settings_key = network.settings_key();
    put(&mut stream, settings_key, network.settings);
    if let Some((name, settings)) = security {
        stream.insert("security".into(), json!(name));
        stream.insert(format!("{name}Settings"), settings);
    }
    put(&mut stream, "finalmask", finalmask);
    Ok(Some(Value::Object(stream)))
}

/// `fm`: the link's own `finalmask`, as JSON. It replaces the masks the link would otherwise
/// get; what it may contain is checked with the rest of the fragment.
pub(crate) fn final_mask(query: &Query) -> Result<Option<Value>, LinkError> {
    match query.get("fm") {
        None => Ok(None),
        Some(text) => match serde_json::from_str::<Value>(text) {
            Ok(mask @ Value::Object(_)) => Ok(Some(mask)),
            _ => Err(LinkError::Invalid("fm")),
        },
    }
}
