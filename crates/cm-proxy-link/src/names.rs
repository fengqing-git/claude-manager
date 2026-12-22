//! Setting names as Xray reads them. Its JSON reader, Go's `encoding/json`, takes a name in any
//! letter case, and `ſ` and the Kelvin sign for `s` and `k`. Every fragment is brought to Xray's
//! own spelling before anything looks at it, so what is checked, described and stored here is
//! what Xray reads.

use std::collections::BTreeSet;

use serde_json::Value;

use crate::LinkError;
use crate::error::CONFIG_KEYS;
use crate::fragment::Object;
use crate::validate::{ENV_KEYS, FORBIDDEN_KEYS, OUTBOUND_KEYS};

/// The names of settings this crate and the daemon look for or write, as Xray spells them.
/// Every name looked up anywhere must be listed here, so that it is found in every spelling
/// Xray takes.
const NAMES: &[&[&str]] = &[
    CONFIG_KEYS,
    OUTBOUND_KEYS,
    FORBIDDEN_KEYS,
    ENV_KEYS,
    &["proxySettings", "sendThrough"],
    SERVER_NAMES,
    STREAM_NAMES,
    SECURITY_NAMES,
    MASK_NAMES,
];

/// Who the outbound connects to, and as whom.
const SERVER_NAMES: &[&str] = &[
    "vnext",
    "servers",
    "users",
    "accounts",
    "id",
    "email",
    "level",
    "flow",
    "encryption",
    "user",
    "username",
    "pass",
    "password",
    "method",
    "version",
    "auth",
    "secretKey",
    "peers",
    "endpoint",
    "publicKey",
    "preSharedKey",
    "allowedIPs",
    "keepAlive",
    "reserved",
    "mtu",
    "noKernelTun",
    "remoteDNS",
];

/// The transport and its socket.
const STREAM_NAMES: &[&str] = &[
    "network",
    "rawSettings",
    "tcpSettings",
    "wsSettings",
    "httpupgradeSettings",
    "grpcSettings",
    "xhttpSettings",
    "splithttpSettings",
    "kcpSettings",
    "hysteriaSettings",
    "header",
    "headers",
    "request",
    "host",
    "path",
    "serviceName",
    "authority",
    "multiMode",
    "mode",
    "extra",
    "downloadSettings",
    "sockopt",
    "dialerProxy",
    "penetrate",
    "domainStrategy",
    "addressPortStrategy",
];

const SECURITY_NAMES: &[&str] = &[
    "security",
    "tlsSettings",
    "realitySettings",
    "allowInsecure",
    "serverName",
    "fingerprint",
    "alpn",
    "echConfigList",
    "pinnedPeerCertSha256",
    "verifyPeerCertByName",
    "certificates",
    "certificateFile",
    "keyFile",
    "shortId",
    "spiderX",
    "mldsa65Verify",
];

const MASK_NAMES: &[&str] = &[
    "finalmask",
    "udp",
    "type",
    "value",
    "packetSize",
    "quicParams",
    "congestion",
    "brutalUp",
    "brutalDown",
];

/// `value` with the names in it as Xray spells them, at any depth. Two names in one object that
/// Xray takes for the same setting are refused: which of them counts depends on their order.
pub(crate) fn normalize(value: Value) -> Result<Value, LinkError> {
    match value {
        Value::Object(object) => normalize_object(object).map(Value::Object),
        Value::Array(items) => items
            .into_iter()
            .map(normalize)
            .collect::<Result<_, _>>()
            .map(Value::Array),
        _ => Ok(value),
    }
}

fn normalize_object(object: Object) -> Result<Object, LinkError> {
    let mut seen = BTreeSet::new();
    let mut normalized = Object::new();
    for (name, value) in object {
        let folded = fold(&name);
        let known = known(&folded);
        if !seen.insert(folded) {
            let name = known.unwrap_or("an unknown field");
            return Err(LinkError::Repeated(name.to_owned()));
        }
        let value = match value {
            // A header map: its keys are header names.
            Value::Object(_) if known == Some("headers") => value,
            _ => normalize(value)?,
        };
        normalized.insert(known.map_or(name, str::to_owned), value);
    }
    Ok(normalized)
}

fn known(folded: &str) -> Option<&'static str> {
    NAMES
        .iter()
        .copied()
        .flatten()
        .copied()
        .find(|name| name.eq_ignore_ascii_case(folded))
}

/// `name` in the form that is equal for all the spellings Xray takes for one setting.
fn fold(name: &str) -> String {
    name.chars()
        .map(|letter| match letter {
            '\u{17f}' => 's',
            '\u{212a}' => 'k',
            _ => letter.to_ascii_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod list_tests;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn names_get_xrays_spelling_at_any_depth() {
        let read = normalize(json!({
            "OUTBOUNDS": [{
                "Protocol": "vless",
                "\u{17f}treamsettings": {
                    "SockOpt": { "DIALERPROXY": "Hop", "mar\u{212a}": 1 },
                    "FinalMask": { "UDP": [[{ "Type": "Noise" }]] },
                },
            }],
        }));
        assert_eq!(
            read,
            Ok(json!({
                "outbounds": [{
                    "protocol": "vless",
                    "streamSettings": {
                        "sockopt": { "dialerProxy": "Hop", "mark": 1 },
                        "finalmask": { "udp": [[{ "type": "Noise" }]] },
                    },
                }],
            }))
        );
    }

    #[test]
    fn other_names_stay_as_they_are() {
        let value = json!({
            "V6Only": true,
            "master_key_log": 1,
            "master-key-log": 2,
            "備註": "Tokyo",
            "\u{130}d": 3,
        });
        assert_eq!(normalize(value.clone()), Ok(value));
    }

    #[test]
    fn header_maps_keep_their_names() {
        let value = json!({ "headers": { "Host": "a.example", "host": "b.example", "Path": "/" } });
        assert_eq!(normalize(value.clone()), Ok(value.clone()));
        assert_eq!(
            normalize(json!({ "Headers": value["headers"] })),
            Ok(value),
            "the map's own name is a setting"
        );
        assert_eq!(
            normalize(json!({ "headers": [{ "Path": "/" }] })),
            Ok(json!({ "headers": [{ "path": "/" }] })),
            "only a map holds header names"
        );
    }

    #[test]
    fn one_setting_under_two_names_is_refused() {
        let repeated = |name: &str| Err(LinkError::Repeated(name.to_owned()));
        for (value, name) in [
            (json!({ "address": "a", "Address": "b" }), "address"),
            (json!({ "ADDRESS": "a", "Address": "b" }), "address"),
            (json!({ "settings": {}, "\u{17f}ettings": {} }), "settings"),
            (json!([{ "v6only": 1, "V6Only": 0 }]), "an unknown field"),
        ] {
            assert_eq!(normalize(value), repeated(name));
        }
    }

    #[test]
    fn every_name_has_one_spelling() {
        let mut spellings = std::collections::BTreeMap::new();
        for name in NAMES.iter().copied().flatten().copied() {
            let first = *spellings.entry(fold(name)).or_insert(name);
            assert_eq!(first, name);
            assert!(name.is_ascii());
        }
    }
}
