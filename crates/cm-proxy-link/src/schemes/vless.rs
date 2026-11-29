//! `vless://uuid@host:port?encryption=…&flow=…&security=…&type=…#name`

use serde_json::json;

use super::Parsed;
use crate::LinkError;
use crate::fragment::{Fragment, outbound, server};
use crate::stream::{self, Security};
use crate::text::decode_base64;
use crate::uri::Link;

pub(crate) const FLOWS: &[&str] = &["xtls-rprx-vision", "xtls-rprx-vision-udp443"];

pub(super) fn read(rest: &str) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let query = &link.query;
    let id = link.user().ok_or(LinkError::Missing("uuid"))?;
    if !is_user_id(&id) {
        return Err(LinkError::Invalid("uuid"));
    }
    let mut settings = server(&link.host()?, link.port(None)?);
    settings.insert("id".into(), json!(id));
    let encryption = query.get("encryption").unwrap_or("none");
    if !is_encryption(encryption) {
        return Err(LinkError::unsupported("encryption"));
    }
    settings.insert("encryption".into(), json!(encryption));
    if let Some(flow) = query.get("flow") {
        let flow = FLOWS
            .iter()
            .find(|known| **known == flow)
            .ok_or_else(|| LinkError::unsupported("flow"))?;
        settings.insert("flow".into(), json!(flow));
    }
    let stream = stream::from_query(query, Security::None)?;
    Ok(Parsed::Core {
        fragment: Fragment::outbound(outbound("vless", settings, stream)),
        name: link.name,
    })
}

/// A UUID, or a custom id of up to 30 bytes, which Xray maps to a UUID.
pub(crate) fn is_user_id(id: &str) -> bool {
    let is_uuid = id.len() == 36
        && id.bytes().enumerate().all(|(index, b)| match index {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        });
    is_uuid || (1..=30).contains(&id.len())
}

/// `none`, or VLESS Encryption as Xray reads it:
/// `mlkem768x25519plus.<native|xorpub|random>.<1rtt|0rtt>.<padding…>.<key…>`.
pub(crate) fn is_encryption(encryption: &str) -> bool {
    if encryption == "none" {
        return true;
    }
    let parts: Vec<&str> = encryption.split('.').collect();
    parts.len() >= 4
        && parts[0] == "mlkem768x25519plus"
        && matches!(parts[1], "native" | "xorpub" | "random")
        && matches!(parts[2], "1rtt" | "0rtt")
        && parts[3..].iter().all(|part| {
            part.len() < 20 || decode_base64(part).is_some_and(|key| matches!(key.len(), 32 | 1184))
        })
}
