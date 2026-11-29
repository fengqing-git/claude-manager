//! The transport of a link (`type` and its `host`, `path`, `serviceName`, `mode`, `extra`,
//! `headerType`, `seed`) as Xray stream settings.

use serde_json::{Map, Value, json};

use crate::LinkError;
use crate::fragment::put;
use crate::text::split_list;
use crate::uri::Query;

const XHTTP_MODES: &[&str] = &["auto", "packet-up", "stream-up", "stream-one"];

pub(crate) struct Network {
    /// Xray's name: `raw`, `ws`, `httpupgrade`, `grpc`, `xhttp` or `kcp`.
    pub(crate) name: &'static str,
    pub(crate) settings: Option<Value>,
    /// UDP masks the transport needs (mKCP's legacy obfuscation).
    pub(crate) masks: Vec<Value>,
}

impl Network {
    fn new(name: &'static str, settings: Option<Value>) -> Self {
        Self {
            name,
            settings,
            masks: Vec::new(),
        }
    }

    /// The key of this transport's settings in `streamSettings`.
    pub(crate) fn settings_key(&self) -> &'static str {
        match self.name {
            "ws" => "wsSettings",
            "httpupgrade" => "httpupgradeSettings",
            "grpc" => "grpcSettings",
            "xhttp" => "xhttpSettings",
            "kcp" => "kcpSettings",
            _ => "rawSettings",
        }
    }
}

pub(crate) fn from_query(query: &Query) -> Result<Network, LinkError> {
    let network = query
        .get("type")
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let host = query.get("host");
    let path = query.get("path");
    let header = query
        .get("headerType")
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "none".to_owned());
    match network.as_str() {
        "" | "tcp" | "raw" => match header.as_str() {
            "none" => Ok(Network::new("raw", None)),
            "http" => Ok(Network::new("raw", Some(http_header(host, path)))),
            _ => Err(LinkError::unsupported("headerType")),
        },
        "ws" | "websocket" => Ok(Network::new("ws", Some(host_and_path(host, path)))),
        "httpupgrade" => Ok(Network::new("httpupgrade", Some(host_and_path(host, path)))),
        "grpc" | "gun" => grpc(query).map(|settings| Network::new("grpc", Some(settings))),
        "xhttp" | "splithttp" => {
            xhttp(query, host, path).map(|settings| Network::new("xhttp", Some(settings)))
        }
        "kcp" | "mkcp" => Ok(Network {
            name: "kcp",
            settings: None,
            masks: kcp_masks(&header, query.get("seed"))?,
        }),
        "h2" | "http" => Err(LinkError::unsupported("h2")),
        "quic" => Err(LinkError::unsupported("quic")),
        _ => Err(LinkError::unsupported("type")),
    }
}

fn host_and_path(host: Option<&str>, path: Option<&str>) -> Value {
    let mut settings = Map::new();
    settings.insert("path".into(), json!(path.unwrap_or("/")));
    put(&mut settings, "host", host.map(|host| json!(host)));
    Value::Object(settings)
}

/// RAW's HTTP camouflage: requests to `path` (comma-separated) with these `Host` values.
fn http_header(host: Option<&str>, path: Option<&str>) -> Value {
    let paths = path.map(split_list).filter(|paths| !paths.is_empty());
    let mut request = Map::new();
    request.insert("path".into(), json!(paths.unwrap_or_else(|| vec!["/"])));
    if let Some(hosts) = host.map(split_list).filter(|hosts| !hosts.is_empty()) {
        request.insert("headers".into(), json!({ "Host": hosts }));
    }
    json!({ "header": { "type": "http", "request": request } })
}

fn grpc(query: &Query) -> Result<Value, LinkError> {
    let mut settings = Map::new();
    put(
        &mut settings,
        "serviceName",
        query
            .any(&["serviceName", "service_name"])
            .map(|name| json!(name)),
    );
    put(
        &mut settings,
        "authority",
        query.get("authority").map(|authority| json!(authority)),
    );
    match query.get("mode").map(str::to_ascii_lowercase).as_deref() {
        None | Some("gun") => {}
        Some("multi") => {
            settings.insert("multiMode".into(), json!(true));
        }
        Some(_) => return Err(LinkError::unsupported("mode")),
    }
    Ok(Value::Object(settings))
}

fn xhttp(query: &Query, host: Option<&str>, path: Option<&str>) -> Result<Value, LinkError> {
    let Value::Object(mut settings) = host_and_path(host, path) else {
        return Err(LinkError::Malformed);
    };
    if let Some(mode) = query.get("mode") {
        let mode = XHTTP_MODES
            .iter()
            .find(|known| **known == mode)
            .ok_or_else(|| LinkError::unsupported("mode"))?;
        settings.insert("mode".into(), json!(mode));
    }
    if let Some(extra) = query.get("extra") {
        // Its contents are checked with the rest of the fragment.
        match serde_json::from_str::<Value>(extra) {
            Ok(extra @ Value::Object(_)) => {
                settings.insert("extra".into(), extra);
            }
            _ => return Err(LinkError::Invalid("extra")),
        }
    }
    Ok(Value::Object(settings))
}

/// mKCP's obfuscation from before Xray moved it into masks, as v2rayN writes it: the seed
/// (or the original simple one) first, then the packet header.
fn kcp_masks(header: &str, seed: Option<&str>) -> Result<Vec<Value>, LinkError> {
    let mut masks = vec![match seed {
        Some(seed) => json!({ "type": "mkcp-legacy", "settings": { "value": seed } }),
        None => json!({ "type": "mkcp-legacy" }),
    }];
    let header = match header {
        "none" => None,
        "wechat-video" | "wechat" => Some("wechat"),
        "srtp" => Some("srtp"),
        "utp" => Some("utp"),
        "dtls" => Some("dtls"),
        "wireguard" => Some("wireguard"),
        "dns" => Some("dns"),
        _ => return Err(LinkError::unsupported("headerType")),
    };
    if let Some(header) = header {
        masks.push(json!({ "type": "mkcp-legacy", "settings": { "header": header } }));
    }
    Ok(masks)
}

/// The transport's name for a proxy's description; plain RAW has none.
pub(crate) fn display_name(stream: &Value) -> Option<&'static str> {
    let network = stream
        .get("network")
        .and_then(Value::as_str)
        .unwrap_or("raw");
    match network {
        "ws" | "websocket" => Some("WebSocket"),
        "httpupgrade" => Some("HTTPUpgrade"),
        "grpc" => Some("gRPC"),
        "xhttp" | "splithttp" => Some("XHTTP"),
        "kcp" | "mkcp" => Some("mKCP"),
        "raw" | "tcp" => {
            let header = stream
                .get("rawSettings")
                .or_else(|| stream.get("tcpSettings"))
                .and_then(|settings| settings.pointer("/header/type"))
                .and_then(Value::as_str);
            (header == Some("http")).then_some("HTTP obfs")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(query: &str) -> Result<(String, Option<Value>, Vec<Value>), LinkError> {
        from_query(&Query::parse(query))
            .map(|network| (network.name.to_owned(), network.settings, network.masks))
    }

    #[test]
    fn reads_every_transport_xray_has() {
        let (name, settings, _) =
            build("type=ws&host=cdn.example.com&path=%2Fws%3Fed%3D2048").unwrap();
        assert_eq!(name, "ws");
        assert_eq!(
            settings,
            Some(json!({ "path": "/ws?ed=2048", "host": "cdn.example.com" }))
        );
        let (_, settings, _) = build("type=grpc&serviceName=svc&mode=multi").unwrap();
        assert_eq!(
            settings,
            Some(json!({ "serviceName": "svc", "multiMode": true }))
        );
        let (_, settings, _) =
            build("type=xhttp&mode=packet-up&extra=%7B%22xmux%22%3A%7B%7D%7D").unwrap();
        assert_eq!(
            settings,
            Some(json!({ "path": "/", "mode": "packet-up", "extra": { "xmux": {} } }))
        );
        let (_, _, masks) = build("type=kcp&headerType=wechat-video&seed=s33d").unwrap();
        assert_eq!(
            masks,
            [
                json!({ "type": "mkcp-legacy", "settings": { "value": "s33d" } }),
                json!({ "type": "mkcp-legacy", "settings": { "header": "wechat" } }),
            ]
        );
    }

    #[test]
    fn refuses_transports_xray_removed() {
        assert_eq!(build("type=h2").err(), Some(LinkError::unsupported("h2")));
        assert_eq!(
            build("type=quic").err(),
            Some(LinkError::unsupported("quic"))
        );
        assert_eq!(
            build("type=xhttp&mode=fast").err(),
            Some(LinkError::unsupported("mode"))
        );
        assert_eq!(
            build("type=xhttp&extra=%5B%5D").err(),
            Some(LinkError::Invalid("extra"))
        );
        assert_eq!(
            build("type=tcp&headerType=srtp").err(),
            Some(LinkError::unsupported("headerType"))
        );
    }
}
