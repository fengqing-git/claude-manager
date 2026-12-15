//! The services the app gives plugins itself, not from the daemon's method table. A call names
//! one as `<interface>.<function>`, the function in lower camel case (`storage.readFile`); its
//! `params` is an object of the function's arguments by name, `null` for none. Bytes travel as
//! standard base64 with padding.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// [`FetchParams`] → [`HttpResponse`]. Needs `network`.
pub const HTTP_FETCH: &str = "http.fetch";
/// [`KeyParams`] → the value, or `null` when the key is not set.
pub const STORAGE_GET: &str = "storage.get";
/// [`SetParams`] → `null`.
pub const STORAGE_SET: &str = "storage.set";
/// [`KeyParams`] → `null`, also when the key is not set.
pub const STORAGE_DELETE: &str = "storage.delete";
/// [`PrefixParams`] → the keys that start with the prefix, in order.
pub const STORAGE_KEYS: &str = "storage.keys";
/// [`PathParams`] → the file's bytes in base64.
pub const STORAGE_READ_FILE: &str = "storage.readFile";
/// [`WriteFileParams`] → `null`.
pub const STORAGE_WRITE_FILE: &str = "storage.writeFile";
/// [`PathParams`] → `null`, also when there is no such file.
pub const STORAGE_DELETE_FILE: &str = "storage.deleteFile";
/// `null` → [`StorageFile`]s, in order of their paths.
pub const STORAGE_FILES: &str = "storage.files";
/// [`NotifyParams`] → `null`. Needs `notify`.
pub const NOTIFY_SEND: &str = "notify.send";
/// [`PageParams`] → `null`. Needs `ui`.
pub const UI_OPEN: &str = "ui.open";
/// [`PostMessageParams`] → `null`. Needs `ui`.
pub const UI_POST_MESSAGE: &str = "ui.postMessage";
/// `null` → [`ColorScheme`]. Needs no permission.
pub const UI_THEME: &str = "ui.theme";
/// `null` → a language tag such as `"zh-TW"`. Needs no permission.
pub const UI_LOCALE: &str = "ui.locale";

/// Every host service a call may name.
pub const SERVICES: &[&str] = &[
    HTTP_FETCH,
    STORAGE_GET,
    STORAGE_SET,
    STORAGE_DELETE,
    STORAGE_KEYS,
    STORAGE_READ_FILE,
    STORAGE_WRITE_FILE,
    STORAGE_DELETE_FILE,
    STORAGE_FILES,
    NOTIFY_SEND,
    UI_OPEN,
    UI_POST_MESSAGE,
    UI_THEME,
    UI_LOCALE,
];

/// Names that belong to the plugin host and the plugin, never to a daemon method: the services
/// above, what the plugin host answers by itself (`clock`), what has frames of its own (`log`,
/// `events`), and the plugin's exports.
pub const HOST_PREFIXES: &[&str] = &[
    "http.",
    "storage.",
    "notify.",
    "ui.",
    "clock.",
    "log.",
    "events.",
    "lifecycle.",
    "tools.",
    "ui-messages.",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FetchParams {
    pub request: HttpRequest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpRequest {
    /// Such as `GET`.
    pub method: String,
    pub url: String,
    /// Names and values in order; a name may come more than once.
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default, with = "optional_base64")]
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    #[serde(with = "base64_bytes")]
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyParams {
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetParams {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixParams {
    #[serde(default)]
    pub prefix: String,
}

/// A file in the plugin's own storage, with `/` between the parts of its path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathParams {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFileParams {
    pub path: String,
    #[serde(with = "base64_bytes")]
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotifyParams {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageParams {
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostMessageParams {
    pub page: String,
    pub json: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorScheme {
    Light,
    Dark,
}

/// Bytes as base64 text.
pub fn encode_bytes(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

pub fn decode_bytes(text: &str) -> Result<Vec<u8>, base64::DecodeError> {
    STANDARD.decode(text)
}

mod base64_bytes {
    use super::*;

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode_bytes(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(deserializer)?;
        decode_bytes(&text).map_err(serde::de::Error::custom)
    }
}

mod optional_base64 {
    use super::*;

    pub(super) fn serialize<S: Serializer>(
        bytes: &Option<Vec<u8>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match bytes {
            Some(bytes) => serializer.serialize_some(&encode_bytes(bytes)),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Vec<u8>>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| decode_bytes(&text).map_err(serde::de::Error::custom))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_fetch_carries_its_request_by_name_and_bytes_as_base64() {
        let params = FetchParams {
            request: HttpRequest {
                method: "POST".into(),
                url: "https://api.example.com/v1".into(),
                headers: vec![("content-type".into(), "text/plain".into())],
                body: Some(b"hi".to_vec()),
            },
        };
        let value = serde_json::to_value(&params).unwrap();
        assert_eq!(
            value,
            json!({"request": {"method": "POST", "url": "https://api.example.com/v1",
                               "headers": [["content-type", "text/plain"]], "body": "aGk="}})
        );
        assert_eq!(
            serde_json::from_value::<FetchParams>(value).unwrap(),
            params
        );
        let bare: FetchParams = serde_json::from_value(
            json!({"request": {"method": "GET", "url": "https://a.example", "body": null}}),
        )
        .unwrap();
        assert_eq!((bare.request.headers.len(), bare.request.body), (0, None));
        let response = HttpResponse {
            status: 204,
            headers: Vec::new(),
            body: Vec::new(),
        };
        assert_eq!(
            serde_json::to_value(&response).unwrap(),
            json!({"status": 204, "headers": [], "body": ""})
        );
    }

    #[test]
    fn storage_takes_its_arguments_by_name() {
        let write: WriteFileParams =
            serde_json::from_value(json!({"path": "cache/a.json", "bytes": "e30="})).unwrap();
        assert_eq!(write.bytes, b"{}");
        assert!(
            serde_json::from_value::<WriteFileParams>(json!({"path": "a", "bytes": "%%"})).is_err()
        );
        let keys: PrefixParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(keys.prefix, "");
        assert_eq!(
            serde_json::to_value(ColorScheme::Dark).unwrap(),
            json!("dark")
        );
    }

    #[test]
    fn every_service_has_a_host_prefix() {
        for service in SERVICES {
            assert!(
                HOST_PREFIXES
                    .iter()
                    .any(|prefix| service.starts_with(prefix)),
                "{service}"
            );
        }
    }
}
