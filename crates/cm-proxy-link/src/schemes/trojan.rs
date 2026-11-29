//! `trojan://password@host:port?sni=…#name`; TLS unless `security` says otherwise.

use serde_json::json;

use super::Parsed;
use crate::LinkError;
use crate::fragment::{Fragment, outbound, server};
use crate::stream::{self, Security};
use crate::uri::Link;

pub(super) fn read(rest: &str) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let query = &link.query;
    let password = link.user().ok_or(LinkError::Missing("password"))?;
    // Trojan-Go's extra Shadowsocks layer and plugins, and the XTLS flows of old.
    if query
        .get("encryption")
        .is_some_and(|encryption| !encryption.eq_ignore_ascii_case("none"))
    {
        return Err(LinkError::unsupported("encryption"));
    }
    query.refuse(&["flow", "plugin"])?;
    let mut settings = server(&link.host()?, link.port(None)?);
    settings.insert("password".into(), json!(password));
    let stream = stream::from_query(query, Security::Tls)?;
    Ok(Parsed::Core {
        fragment: Fragment::outbound(outbound("trojan", settings, stream)),
        name: link.name,
    })
}
