//! HTTP proxies (`http://user:pass@host:port`), and HTTPS ones, which reach the proxy over TLS.

use serde_json::json;

use super::Parsed;
use crate::LinkError;
use crate::fragment::{Fragment, outbound, server};
use crate::stream::security;
use crate::text::percent_decode;
use crate::uri::Link;

const MAX_CREDENTIAL_BYTES: usize = 255;

pub(super) fn read(rest: &str, is_https: bool) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let host = link.host()?;
    let port = link.port(Some(if is_https { 443 } else { 80 }))?;
    let mut settings = server(&host, port);
    if let Some(userinfo) = link.userinfo.filter(|info| !info.is_empty()) {
        let (user, password) = match link.user_and_password() {
            Some(pair) => pair,
            None => (percent_decode(userinfo), String::new()),
        };
        if user.is_empty() || user.len() > MAX_CREDENTIAL_BYTES {
            return Err(LinkError::Credentials);
        }
        if password.len() > MAX_CREDENTIAL_BYTES {
            return Err(LinkError::Credentials);
        }
        settings.insert("user".into(), json!(user));
        if !password.is_empty() {
            settings.insert("pass".into(), json!(password));
        }
    }
    let stream = match is_https {
        true => Some(json!({
            "network": "raw",
            "security": "tls",
            "tlsSettings": security::tls(&link.query, true)?,
        })),
        false => None,
    };
    Ok(Parsed::Core {
        fragment: Fragment::outbound(outbound("http", settings, stream)),
        name: link.name,
    })
}
