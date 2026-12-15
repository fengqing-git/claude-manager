//! The account server's public signing keys, by key id (`keyId` in signed documents). A key's
//! id is the first 8 bytes of the SHA-256 of its 32 raw bytes, in lowercase hex; lists that
//! name a key by any other id are refused.
//!
//! A key list is text: one key per line as `<keyId> <key>` (a space, `:` or `=` between them,
//! `#` starts a comment), or JSON: one `{"keyId": …, "publicKey": …}` object (the server's
//! `signing-public.json`), a list of them, the same inside `{"keys": […]}`, or
//! `{"<keyId>": "<key>"}`. A key is 32 raw bytes, or an Ed25519 SubjectPublicKeyInfo, written
//! as base64 (standard or URL-safe, padded or not) or hex.

use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// DER prefix of an Ed25519 SubjectPublicKeyInfo; the 32 key bytes follow.
const SPKI_PREFIX: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];
const MAX_KEYS: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("invalid key id {0:?}")]
    Id(String),
    #[error("the key named {named:?} has the id {actual:?}")]
    WrongId { named: String, actual: String },
    #[error("the key {0:?} is not an Ed25519 public key")]
    Key(String),
    #[error("the key list is not valid: {0}")]
    List(String),
}

/// Why a signature was not accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SignatureError {
    #[error("signed with a key this build does not trust")]
    UnknownKey,
    #[error("the signature does not verify")]
    Mismatch,
}

#[derive(Clone, Default)]
pub struct SigningKeys {
    keys: BTreeMap<String, VerifyingKey>,
}

impl SigningKeys {
    pub fn parse(text: &str) -> Result<Self, KeyError> {
        let text = text.trim();
        let mut keys = Self::default();
        if text.starts_with('{') || text.starts_with('[') {
            let value: Value =
                serde_json::from_str(text).map_err(|error| KeyError::List(error.to_string()))?;
            for (id, key) in json_entries(&value)? {
                keys.insert(&id, &key)?;
            }
            return Ok(keys);
        }
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let (id, key) = line
                .split_once([' ', '\t', ':', '='])
                .ok_or_else(|| KeyError::List(format!("expected `<keyId> <key>`: {line:?}")))?;
            keys.insert(id.trim(), key.trim())?;
        }
        Ok(keys)
    }

    /// One key, under the id it has; tests and the development server use this.
    pub fn single(key: [u8; 32]) -> Result<Self, KeyError> {
        let id = key_id(&key);
        let key = VerifyingKey::from_bytes(&key).map_err(|_| KeyError::Key(id.clone()))?;
        let mut keys = Self::default();
        keys.keys.insert(id, key);
        Ok(keys)
    }

    pub(crate) fn extend(&mut self, other: Self) {
        self.keys.extend(other.keys);
    }

    pub(crate) fn ids(&self) -> Vec<&str> {
        self.keys.keys().map(String::as_str).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub(crate) fn contains(&self, key_id: &str) -> bool {
        self.keys.contains_key(key_id)
    }

    /// Checks `signature` over exactly `message` with the key named `key_id`.
    pub(crate) fn verify(
        &self,
        key_id: &str,
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), SignatureError> {
        let key = self.keys.get(key_id).ok_or(SignatureError::UnknownKey)?;
        let signature = Signature::from_slice(signature).map_err(|_| SignatureError::Mismatch)?;
        key.verify_strict(message, &signature)
            .map_err(|_| SignatureError::Mismatch)
    }

    fn insert(&mut self, id: &str, text: &str) -> Result<(), KeyError> {
        check_id(id)?;
        if self.keys.len() >= MAX_KEYS {
            return Err(KeyError::List("too many keys".into()));
        }
        let bytes = decode_key(text).ok_or_else(|| KeyError::Key(id.to_owned()))?;
        let actual = key_id(&bytes);
        if actual != id {
            return Err(KeyError::WrongId {
                named: id.to_owned(),
                actual,
            });
        }
        let key = VerifyingKey::from_bytes(&bytes).map_err(|_| KeyError::Key(id.to_owned()))?;
        self.keys.insert(id.to_owned(), key);
        Ok(())
    }
}

/// The id the server gives a key: its SHA-256, first 8 bytes, lowercase hex.
pub(crate) fn key_id(key: &[u8; 32]) -> String {
    Sha256::digest(key)[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn json_entries(value: &Value) -> Result<Vec<(String, String)>, KeyError> {
    let malformed = || KeyError::List("expected key objects with keyId and publicKey".into());
    let field = |object: &serde_json::Map<String, Value>, names: &[&str]| {
        names
            .iter()
            .find_map(|name| object.get(*name).and_then(Value::as_str))
            .map(str::to_owned)
    };
    match value {
        Value::Array(items) => items
            .iter()
            .map(|item| {
                let object = item.as_object().ok_or_else(malformed)?;
                let id = field(object, &["keyId", "key_id", "kid", "id"]).ok_or_else(malformed)?;
                let key =
                    field(object, &["publicKey", "public_key", "key"]).ok_or_else(malformed)?;
                Ok((id, key))
            })
            .collect(),
        Value::Object(object) if object.contains_key("publicKey") => {
            let key = field(object, &["publicKey"]).ok_or_else(malformed)?;
            let id = match field(object, &["keyId", "key_id", "kid", "id"]) {
                Some(id) => id,
                None => key_id(&decode_key(&key).ok_or_else(|| KeyError::Key(key.clone()))?),
            };
            Ok(vec![(id, key)])
        }
        Value::Object(object) => match object.get("keys") {
            Some(keys) => json_entries(keys),
            None => object
                .iter()
                .map(|(id, key)| Ok((id.clone(), key.as_str().ok_or_else(malformed)?.to_owned())))
                .collect(),
        },
        _ => Err(malformed()),
    }
}

fn check_id(id: &str) -> Result<(), KeyError> {
    let is_valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    if is_valid {
        Ok(())
    } else {
        Err(KeyError::Id(id.to_owned()))
    }
}

fn decode_key(text: &str) -> Option<[u8; 32]> {
    let text = text.trim();
    let bytes = if text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        (0..32)
            .map(|index| u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok())
            .collect::<Option<Vec<u8>>>()?
    } else {
        [STANDARD, STANDARD_NO_PAD, URL_SAFE, URL_SAFE_NO_PAD]
            .iter()
            .find_map(|engine| engine.decode(text).ok())?
    };
    let raw = match bytes.len() {
        32 => bytes.as_slice(),
        44 if bytes.starts_with(&SPKI_PREFIX) => &bytes[SPKI_PREFIX.len()..],
        _ => return None,
    };
    raw.try_into().ok()
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    fn key(seed: u8) -> SigningKey {
        SigningKey::from_bytes(&[seed; 32])
    }

    #[test]
    fn reads_every_list_format() {
        let public = key(1).verifying_key().to_bytes();
        let id = key_id(&public);
        let mut spki = SPKI_PREFIX.to_vec();
        spki.extend_from_slice(&public);
        let hex: String = public.iter().map(|byte| format!("{byte:02x}")).collect();
        let lists = [
            format!("{id} {}", STANDARD.encode(public)),
            format!("# keys\n{id}:{}\n", URL_SAFE_NO_PAD.encode(public)),
            format!("{id}={hex}"),
            format!("{id} {}", STANDARD.encode(&spki)),
            format!(
                r#"[{{"keyId":"{id}","publicKey":"{}"}}]"#,
                STANDARD.encode(public)
            ),
            format!(r#"{{"keys":[{{"kid":"{id}","key":"{hex}"}}]}}"#),
            format!(r#"{{"{id}":"{}"}}"#, URL_SAFE.encode(public)),
            format!(
                r#"{{"algorithm":"ed25519","keyId":"{id}","publicKey":"{}","publicKeyHex":"{hex}"}}"#,
                URL_SAFE_NO_PAD.encode(public)
            ),
            format!(r#"{{"publicKey":"{}"}}"#, URL_SAFE_NO_PAD.encode(public)),
        ];
        for list in lists {
            let keys = SigningKeys::parse(&list).unwrap_or_else(|error| panic!("{list}: {error}"));
            assert_eq!(keys.ids(), [id.as_str()], "{list}");
        }
    }

    #[test]
    fn reads_the_development_servers_key() {
        let keys = SigningKeys::parse(
            r#"{"algorithm":"ed25519","keyId":"1427647942a6a4ea","publicKey":"h1g4_sX4fmdxD27a-WLHpcNjoxVCYIrpVHodZBUWnuw","publicKeyHex":"875838fec5f87e67710f6edaf962c7a5c363a31542608ae9547a1d6415169eec"}"#,
        )
        .unwrap();
        assert_eq!(keys.ids(), ["1427647942a6a4ea"]);
    }

    #[test]
    fn refuses_bad_ids_keys_and_conflicts() {
        let public = key(1).verifying_key().to_bytes();
        let id = key_id(&public);
        let encoded = STANDARD.encode(public);
        assert!(matches!(
            SigningKeys::parse(&format!("bad/id {encoded}")),
            Err(KeyError::Id(_))
        ));
        assert!(matches!(
            SigningKeys::parse(&format!("{id} AAAA")),
            Err(KeyError::Key(_))
        ));
        assert!(matches!(
            SigningKeys::parse(&format!("dev-1 {encoded}")),
            Err(KeyError::WrongId { .. })
        ));
        let other = STANDARD.encode(key(2).verifying_key().to_bytes());
        assert!(matches!(
            SigningKeys::parse(&format!("{id} {other}")),
            Err(KeyError::WrongId { .. })
        ));
        assert!(SigningKeys::parse(&format!("{id} {encoded}\n{id} {encoded}")).is_ok());
    }

    #[test]
    fn verifies_only_with_the_named_key() {
        let signer = key(3);
        let keys = SigningKeys::single(signer.verifying_key().to_bytes()).unwrap();
        let id = key_id(&signer.verifying_key().to_bytes());
        let signature = signer.sign(b"payload").to_bytes();
        assert_eq!(keys.verify(&id, b"payload", &signature), Ok(()));
        assert_eq!(
            keys.verify(&id, b"payload!", &signature),
            Err(SignatureError::Mismatch)
        );
        assert_eq!(
            keys.verify("0000000000000000", b"payload", &signature),
            Err(SignatureError::UnknownKey)
        );
        assert_eq!(
            keys.verify(&id, b"payload", &signature[..63]),
            Err(SignatureError::Mismatch)
        );
        let forged = key(4).sign(b"payload").to_bytes();
        assert_eq!(
            keys.verify(&id, b"payload", &forged),
            Err(SignatureError::Mismatch)
        );
    }
}
