//! `vmess://` + base64 of v2rayN's JSON (`add`, `port`, `id`, `scy`, `net`, `type`, `host`,
//! `path`, `tls`, `sni`, …), or the newer `vmess://uuid@host:port?…` form.

use serde_json::{Map, Value, json};

use super::Parsed;
use super::vless::is_user_id;
use crate::LinkError;
use crate::fragment::{Fragment, outbound, server};
use crate::stream::{self, Security};
use crate::text::{clean_name, decode_base64_text};
use crate::uri::{Link, Query, parse_host, parse_port};

pub(super) fn read(rest: &str) -> Result<Parsed, LinkError> {
    let (body, _) = rest.split_once('#').unwrap_or((rest, ""));
    if body.contains('@') {
        return read_standard(rest);
    }
    let text = decode_base64_text(body).ok_or(LinkError::Malformed)?;
    let fields: Map<String, Value> = match serde_json::from_str(&text) {
        Ok(Value::Object(fields)) => fields,
        _ => return Err(LinkError::Malformed),
    };
    let field = |key: &str| -> Option<String> {
        let text = match fields.get(key)? {
            Value::String(text) => text.trim().to_owned(),
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            _ => return None,
        };
        (!text.is_empty()).then_some(text)
    };
    let host = parse_host(&field("add").ok_or(LinkError::Missing("address"))?)?;
    let port = parse_port(&field("port").ok_or(LinkError::Port)?)?;
    let id = field("id").ok_or(LinkError::Missing("uuid"))?;
    let query = Query::from_pairs(query_pairs(&field)?);
    // `aid` is ignored: Xray speaks only AEAD VMess, which servers accept whatever their
    // alter id.
    build(
        server(&host, port),
        id,
        field("scy"),
        &query,
        field("ps").and_then(|name| clean_name(&name)),
    )
}

/// v2rayN's fields as share-link parameters: `net` is the transport, `type` its header (mKCP,
/// RAW) or mode (gRPC, XHTTP), `path` the gRPC service or the mKCP seed.
fn query_pairs(field: &dyn Fn(&str) -> Option<String>) -> Result<Vec<(String, String)>, LinkError> {
    let network = field("net").unwrap_or_default().to_ascii_lowercase();
    let header = field("type");
    let mut pairs = vec![("type", Some(network.clone()))];
    match network.as_str() {
        "grpc" | "gun" => {
            pairs.push(("serviceName", field("path")));
            pairs.push(("mode", header));
            pairs.push(("authority", field("host")));
        }
        "kcp" | "mkcp" => {
            pairs.push(("headerType", header));
            pairs.push(("seed", field("path")));
        }
        "xhttp" | "splithttp" => {
            pairs.push(("mode", header));
            pairs.push(("host", field("host")));
            pairs.push(("path", field("path")));
            pairs.push(("extra", field("extra")));
        }
        _ => {
            pairs.push(("headerType", header));
            pairs.push(("host", field("host")));
            pairs.push(("path", field("path")));
        }
    }
    for key in [
        "sni",
        "alpn",
        "fp",
        "ech",
        "vcn",
        "pcs",
        "fm",
        "insecure",
        "allowInsecure",
    ] {
        pairs.push((key, field(key)));
    }
    match field("tls").map(|tls| tls.to_ascii_lowercase()).as_deref() {
        None | Some("none") => {}
        Some("tls") => pairs.push(("security", Some("tls".to_owned()))),
        Some(_) => return Err(LinkError::unsupported("tls")),
    }
    Ok(pairs
        .into_iter()
        .filter_map(|(key, value)| Some((key.to_owned(), value?)))
        .collect())
}

/// `vmess://uuid@host:port?encryption=auto&security=tls&type=ws…`
fn read_standard(rest: &str) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let id = link.user().ok_or(LinkError::Missing("uuid"))?;
    let settings = server(&link.host()?, link.port(None)?);
    let security = link.query.get("encryption").map(str::to_owned);
    build(settings, id, security, &link.query, link.name)
}

fn build(
    mut settings: Map<String, Value>,
    id: String,
    security: Option<String>,
    query: &Query,
    name: Option<String>,
) -> Result<Parsed, LinkError> {
    if !is_user_id(&id) {
        return Err(LinkError::Invalid("uuid"));
    }
    settings.insert("id".into(), json!(id));
    let security = match security.map(|scy| scy.to_ascii_lowercase()).as_deref() {
        // Xray treats these as auto too.
        None | Some("auto" | "none" | "zero") => "auto",
        Some("aes-128-gcm") => "aes-128-gcm",
        Some("chacha20-poly1305") => "chacha20-poly1305",
        Some(_) => return Err(LinkError::unsupported("scy")),
    };
    settings.insert("security".into(), json!(security));
    let stream = stream::from_query(query, Security::None)?;
    let is_reality = stream
        .as_ref()
        .and_then(|stream| stream.get("security"))
        .is_some_and(|security| security == "reality");
    if is_reality {
        return Err(LinkError::unsupported("security"));
    }
    Ok(Parsed::Core {
        fragment: Fragment::outbound(outbound("vmess", settings, stream)),
        name,
    })
}
