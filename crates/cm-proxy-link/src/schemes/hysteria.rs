//! Hysteria 2: `hysteria2://` or `hy2://auth@host:port[,ports]/?sni=…&obfs=salamander&…`, as
//! Xray's `hysteria` outbound over its `hysteria` transport. Obfuscation and port hopping are
//! UDP masks; bandwidth hints select Brutal.

use std::num::NonZeroU16;

use serde_json::{Map, Value, json};

use super::Parsed;
use crate::LinkError;
use crate::fragment::{Fragment, outbound, server};
use crate::stream::{final_mask, security};
use crate::text::split_list;
use crate::uri::{Link, Query, parse_port};

const DEFAULT_PORT: u16 = 443;
const GECKO_PACKET_SIZE: (u16, u16) = (512, 1200);

pub(super) fn read(rest: &str) -> Result<Parsed, LinkError> {
    let link = Link::split(rest)?;
    let query = &link.query;
    let (port, mut hops) = ports(link.port)?;
    if let Some(extra) = query.get("mport") {
        hops.extend(port_ranges(extra)?);
    }
    let mut settings = server(&link.host()?, port);
    settings.insert("version".into(), json!(2));
    let mut hysteria = Map::new();
    hysteria.insert("version".into(), json!(2));
    if let Some(auth) = link.user() {
        hysteria.insert("auth".into(), json!(auth));
    }
    let mut stream = Map::new();
    stream.insert("network".into(), json!("hysteria"));
    stream.insert("hysteriaSettings".into(), Value::Object(hysteria));
    stream.insert("security".into(), json!("tls"));
    let mut tls = security::tls(query, false)?;
    if let Value::Object(tls) = &mut tls {
        tls.entry("alpn").or_insert_with(|| json!(["h3"]));
    }
    stream.insert("tlsSettings".into(), tls);
    let finalmask = match final_mask(query)? {
        Some(finalmask) => Some(finalmask),
        None => masks(query, &hops)?,
    };
    if let Some(finalmask) = finalmask {
        stream.insert("finalmask".into(), finalmask);
    }
    Ok(Parsed::Core {
        fragment: Fragment::outbound(outbound("hysteria", settings, Some(Value::Object(stream)))),
        name: link.name,
    })
}

/// Port hopping first (Xray needs it at the front), then salamander or gecko; Brutal when the
/// link names a bandwidth.
fn masks(query: &Query, hops: &[(u16, u16)]) -> Result<Option<Value>, LinkError> {
    let mut udp = Vec::new();
    if !hops.is_empty() {
        let ports: Vec<String> = hops
            .iter()
            .map(|(start, end)| match start == end {
                true => start.to_string(),
                false => format!("{start}-{end}"),
            })
            .collect();
        udp.push(json!({
            "type": "udphop",
            "settings": { "mode": "intervallocal,intervalremote", "remotePorts": ports.join(",") },
        }));
    }
    match query.get("obfs").map(str::to_ascii_lowercase).as_deref() {
        None | Some("none") => {}
        Some(kind @ ("salamander" | "gecko")) => {
            let password = query
                .get("obfs-password")
                .ok_or(LinkError::Missing("obfs-password"))?;
            let mut settings = Map::new();
            settings.insert("password".into(), json!(password));
            if kind == "gecko" {
                let min = number(query, "minPacketSize")?.unwrap_or(GECKO_PACKET_SIZE.0);
                let max = number(query, "maxPacketSize")?.unwrap_or(GECKO_PACKET_SIZE.1);
                settings.insert("packetSize".into(), json!(format!("{min}-{max}")));
            }
            udp.push(json!({ "type": "salamander", "settings": settings }));
        }
        Some(_) => return Err(LinkError::unsupported("obfs")),
    }
    let mut finalmask = Map::new();
    if !udp.is_empty() {
        finalmask.insert("udp".into(), Value::Array(udp));
    }
    let up = number(query, "upmbps")?;
    let down = number(query, "downmbps")?;
    if up.is_some() || down.is_some() {
        let mut quic = Map::new();
        quic.insert("congestion".into(), json!("brutal"));
        if let Some(up) = up {
            quic.insert("brutalUp".into(), json!(format!("{up}mbps")));
        }
        if let Some(down) = down {
            quic.insert("brutalDown".into(), json!(format!("{down}mbps")));
        }
        finalmask.insert("quicParams".into(), Value::Object(quic));
    }
    Ok((!finalmask.is_empty()).then_some(Value::Object(finalmask)))
}

/// The authority's port part: `443`, `443,20000-30000` or `20000-30000`. Returns the port to
/// dial first and, when there is more than one port, every range to hop across.
fn ports(text: Option<&str>) -> Result<(NonZeroU16, Vec<(u16, u16)>), LinkError> {
    let Some(text) = text else {
        let port = NonZeroU16::new(DEFAULT_PORT).ok_or(LinkError::Port)?;
        return Ok((port, Vec::new()));
    };
    let ranges = port_ranges(text)?;
    let first = NonZeroU16::new(ranges[0].0).ok_or(LinkError::Port)?;
    if ranges.len() == 1 && ranges[0].0 == ranges[0].1 {
        return Ok((first, Vec::new()));
    }
    Ok((first, ranges))
}

fn port_ranges(text: &str) -> Result<Vec<(u16, u16)>, LinkError> {
    let items = split_list(text);
    if items.is_empty() {
        return Err(LinkError::Port);
    }
    items
        .into_iter()
        .map(|item| {
            let (start, end) = item.split_once(['-', ':']).unwrap_or((item, item));
            let (start, end) = (parse_port(start)?.get(), parse_port(end)?.get());
            if start > end {
                return Err(LinkError::Port);
            }
            Ok((start, end))
        })
        .collect()
}

fn number(query: &Query, key: &'static str) -> Result<Option<u16>, LinkError> {
    query
        .get(key)
        .map(|text| text.parse::<u16>().map_err(|_| LinkError::Invalid(key)))
        .transpose()
}
