//! Helpers shared by the refusal tests.

#![allow(dead_code, reason = "each test file uses a different part")]

use std::cell::RefCell;
use std::collections::BTreeSet;

use cm_proxy_link::{LinkError, parse};
use serde_json::{Value, json};

pub fn unsupported(name: &str) -> LinkError {
    LinkError::UnsupportedOption(name.to_owned())
}

pub fn forbidden(name: &str) -> LinkError {
    LinkError::Forbidden(name.to_owned())
}

/// Each input is refused with exactly its error, and JSON in every spelling of its names.
pub fn assert_refused(cases: &[(String, LinkError)]) {
    for (input, expected) in cases {
        let mut inputs = vec![input.clone()];
        if let Ok(json) = serde_json::from_str::<Value>(input) {
            inputs.extend(spellings(&json).map(|json| json.to_string()));
        }
        for input in inputs {
            match parse(&input) {
                Ok(parsed) => panic!("accepted {input:?}: {parsed:?}"),
                Err(error) => assert_eq!(&error, expected, "{input}"),
            }
        }
    }
}

/// A name in upper case, in lower case, with the letters outside ASCII that Xray reads as `s`
/// and `k`, and with all of that at once, such as `MaſtErKeYlOg`.
const SPELLINGS: [fn(&str) -> String; 4] = [
    str::to_ascii_uppercase,
    str::to_ascii_lowercase,
    |name| {
        name.replace(['s', 'S'], "\u{17f}")
            .replace(['k', 'K'], "\u{212a}")
    },
    |name| {
        name.char_indices()
            .map(|(at, letter)| match letter {
                's' | 'S' => '\u{17f}',
                'k' | 'K' => '\u{212a}',
                _ if at % 2 == 0 => letter.to_ascii_uppercase(),
                _ => letter.to_ascii_lowercase(),
            })
            .collect()
    },
];

/// `json` as it is, then in each spelling: of all its names together, and of one name at a
/// time.
pub fn spellings(json: &Value) -> impl Iterator<Item = Value> {
    let names = RefCell::new(BTreeSet::new());
    let mut spelled = vec![respell(json, &|name| {
        names.borrow_mut().insert(name.to_owned());
        name.to_owned()
    })];
    for spell in SPELLINGS {
        spelled.push(respell(json, &spell));
        spelled.extend(names.borrow().iter().map(|one| {
            respell(json, &|name| {
                if name == one {
                    spell(name)
                } else {
                    name.to_owned()
                }
            })
        }));
    }
    spelled.into_iter()
}

/// `json` with each name in it as `spell` writes it, except in header maps: those are no
/// settings.
pub fn respell(json: &Value, spell: &impl Fn(&str) -> String) -> Value {
    match json {
        Value::Object(object) => object
            .iter()
            .map(|(name, value)| match value {
                Value::Object(_) if name == "headers" => (spell(name), value.clone()),
                _ => (spell(name), respell(value, spell)),
            })
            .collect(),
        Value::Array(items) => items.iter().map(|item| respell(item, spell)).collect(),
        _ => json.clone(),
    }
}

/// Protocols with the list their server may be in, and the list only other protocols have.
pub const SERVER_LISTS: [(&str, &str, &str); 5] = [
    ("vless", "vnext", "servers"),
    ("vmess", "vnext", "servers"),
    ("trojan", "servers", "vnext"),
    ("shadowsocks", "servers", "vnext"),
    ("http", "servers", "vnext"),
];

/// A server as any of [`SERVER_LISTS`] takes it, flat or in a list.
pub fn server(host: &str) -> Value {
    const ID: &str = "b831381d-6324-4d53-ad4f-8cda48b30811";
    json!({
        "address": host, "port": 443, "id": ID, "encryption": "none",
        "method": "aes-128-gcm", "password": "secret",
        "users": [{ "id": ID, "encryption": "none" }],
    })
}

/// A `protocol` outbound over TLS.
pub fn outbound_with(protocol: &str, settings: &Value) -> Value {
    json!({
        "protocol": protocol, "tag": "proxy", "settings": settings,
        "streamSettings": { "security": "tls" },
    })
}

pub fn base64_encode(text: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(text)
}

/// A base64 key as it appears percent-encoded in a query.
pub fn encode(key: &str) -> String {
    key.replace('+', "%2B")
        .replace('/', "%2F")
        .replace('=', "%3D")
}

/// `text` as a query value, every byte that is not a letter or a digit escaped.
pub fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|byte| match byte {
            b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => char::from(byte).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}
