//! Documents the account server signs: the component manifest, receiver plugins of
//! team-managed seats, and app releases (signed offline). Each travels as
//! `{payload, signature, keyId}`: the payload is base64url JSON and the signature is Ed25519
//! over exactly the decoded payload bytes. Every payload names its kind in `typ`, so one kind
//! can never pass for another. (The server also signs passes for earlier versions of the
//! app; this one never asks for them.)

#[cfg(feature = "fake")]
use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use jiff::Timestamp;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
#[cfg(feature = "fake")]
use serde_json::Value;

use super::keys::{SignatureError, SigningKeys};

/// The only payload version this build understands.
pub(crate) const VERSION: u32 = 1;
/// Larger than any manifest the server writes.
const MAX_PAYLOAD: usize = 256 * 1024;
/// What the store's build machine signs before a package document's JSON bytes.
pub(crate) const STORE_PACKAGE_PREFIX: &[u8] = b"cm-store-package\n";
/// The longest package document, in characters of its payload: 2 MiB once decoded.
pub(crate) const MAX_STORE_PACKAGE_CHARS: usize = 2_796_204;
/// An Ed25519 signature.
const SIGNATURE_BYTES: usize = 64;
const MAX_SIGNATURE_CHARS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Signed {
    pub(crate) payload: String,
    pub(crate) signature: String,
    pub(crate) key_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum SignedError {
    #[error("the signed document is malformed")]
    Malformed,
    #[error(transparent)]
    Signature(#[from] SignatureError),
    #[error("the signed document has version {0}")]
    Version(u32),
    #[error("the signed document is a {0:?}, not the kind expected")]
    Kind(String),
}

impl Signed {
    /// The payload, once its signature verifies with one of `keys`.
    pub(crate) fn open<T: DeserializeOwned + Versioned>(
        &self,
        keys: &SigningKeys,
    ) -> Result<T, SignedError> {
        self.open_up_to(keys, MAX_PAYLOAD)
    }

    /// As [`Self::open`], for kinds whose payload may be larger than the usual limit.
    pub(crate) fn open_up_to<T: DeserializeOwned + Versioned>(
        &self,
        keys: &SigningKeys,
        max_payload: usize,
    ) -> Result<T, SignedError> {
        if self.payload.len() > max_payload * 4 / 3 + 4 || self.signature.len() > 128 {
            return Err(SignedError::Malformed);
        }
        let payload = decode(&self.payload).ok_or(SignedError::Malformed)?;
        let signature = decode(&self.signature).ok_or(SignedError::Malformed)?;
        keys.verify(&self.key_id, &payload, &signature)?;
        parse(&payload)
    }

    /// A package document of the store, checked as [`Self::open_strict`] does with the store's
    /// keys: its signature covers [`STORE_PACKAGE_PREFIX`] and then the JSON bytes, so no other
    /// document signed with the same key passes for one.
    pub(crate) fn open_store_package<T: DeserializeOwned + Versioned>(
        &self,
        store_keys: &SigningKeys,
    ) -> Result<T, SignedError> {
        self.open_strict(store_keys, STORE_PACKAGE_PREFIX, MAX_STORE_PACKAGE_CHARS)
    }

    /// The payload of one of the store's documents, checked strictly: at most `max_chars`
    /// characters (not even decoded otherwise), named by a key among `keys`, in unpadded
    /// base64url without stray bits, with a 64-byte signature over `prefix` followed by the JSON
    /// bytes. Only then is the JSON read, exactly as it was signed.
    pub(crate) fn open_strict<T: DeserializeOwned + Versioned>(
        &self,
        keys: &SigningKeys,
        prefix: &[u8],
        max_chars: usize,
    ) -> Result<T, SignedError> {
        if self.payload.len() > max_chars || self.signature.len() > MAX_SIGNATURE_CHARS {
            return Err(SignedError::Malformed);
        }
        if !keys.contains(&self.key_id) {
            return Err(SignatureError::UnknownKey.into());
        }
        let malformed = |_| SignedError::Malformed;
        let json = URL_SAFE_NO_PAD.decode(&self.payload).map_err(malformed)?;
        let signature = URL_SAFE_NO_PAD.decode(&self.signature).map_err(malformed)?;
        if signature.len() != SIGNATURE_BYTES {
            return Err(SignedError::Malformed);
        }
        keys.verify(
            &self.key_id,
            &[prefix, json.as_slice()].concat(),
            &signature,
        )?;
        parse(&json)
    }

    /// Signs `payload` the way the server does. For the development server and tests.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn sign<T: Serialize>(
        payload: &T,
        key_id: &str,
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        use ed25519_dalek::Signer;
        let bytes = serde_json::to_vec(payload).expect("payloads serialize");
        Self {
            signature: URL_SAFE_NO_PAD.encode(key.sign(&bytes).to_bytes()),
            payload: URL_SAFE_NO_PAD.encode(bytes),
            key_id: key_id.to_owned(),
        }
    }

    /// Signs `json` after `prefix`, as the store's build machine signs packages. For tests.
    #[cfg(test)]
    pub(crate) fn sign_prefixed(
        json: &[u8],
        prefix: &[u8],
        key_id: &str,
        key: &ed25519_dalek::SigningKey,
    ) -> Self {
        use ed25519_dalek::Signer;
        let message = [prefix, json].concat();
        Self {
            signature: URL_SAFE_NO_PAD.encode(key.sign(&message).to_bytes()),
            payload: URL_SAFE_NO_PAD.encode(json),
            key_id: key_id.to_owned(),
        }
    }
}

/// The JSON of a payload whose signature verified, once it is of the kind and version expected.
fn parse<T: DeserializeOwned + Versioned>(json: &[u8]) -> Result<T, SignedError> {
    let value: T = serde_json::from_slice(json).map_err(|_| SignedError::Malformed)?;
    if value.typ() != T::TYP {
        return Err(SignedError::Kind(value.typ().to_owned()));
    }
    match value.version() {
        VERSION => Ok(value),
        other => Err(SignedError::Version(other)),
    }
}

fn decode(text: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(text)
        .or_else(|_| URL_SAFE.decode(text))
        .ok()
}

pub(crate) trait Versioned {
    /// What `typ` must say.
    const TYP: &'static str;
    fn version(&self) -> u32;
    fn typ(&self) -> &str;
}

/// A server's component manifest. Builds download their components from GitHub now; only the
/// fake server still serves this, for the old clients it stands in for.
#[cfg(feature = "fake")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManifestPayload {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) platform: String,
    /// The manifest's own version, set by whoever published it.
    pub(crate) version: String,
    pub(crate) components: Vec<ManifestComponent>,
    pub(crate) issued_at: Timestamp,
}

/// One download. At least one digest is present; the strongest one is checked.
#[cfg(feature = "fake")]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ManifestComponent {
    pub(crate) id: String,
    /// `linux-image`; manifests may list other kinds, which this build ignores.
    pub(crate) kind: String,
    pub(crate) version: String,
    pub(crate) url: String,
    pub(crate) size: u64,
    /// Lowercase hex digests of the download.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sha512: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) sha256: Option<String>,
    /// The digest of the Linux image's expanded disk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) raw_sha512: Option<String>,
    #[serde(flatten)]
    pub(crate) extra: BTreeMap<String, Value>,
}

/// A release of the app, signed offline with a release key (never the server's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(not(feature = "fake"), allow(dead_code))] // Only the fake server writes it now.
pub(crate) struct ReleasePayload {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) version: String,
    /// `macos-arm64` or `windows-x64`.
    pub(crate) platform: String,
    /// The download's file name.
    pub(crate) file: String,
    pub(crate) size: u64,
    /// Lowercase hex.
    pub(crate) sha256: String,
    pub(crate) created_at: Timestamp,
}

/// A package a team-managed seat's provider has installed in the seat's Linux
/// (`docs/receiver-plugins.md`); checked further where it is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MonitorPluginPayload {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) id: uuid::Uuid,
    pub(crate) name: String,
    /// Lowercase hex SHA-256 of the zip.
    pub(crate) sha256: String,
    pub(crate) size: u64,
    /// The seats it is for, hashed like the list's `hashes`.
    pub(crate) hashes: Vec<String>,
    pub(crate) issued_at: Timestamp,
}

macro_rules! versioned {
    ($($payload:ty => $typ:literal),+ $(,)?) => {$(
        impl Versioned for $payload {
            const TYP: &'static str = $typ;

            fn version(&self) -> u32 {
                self.v
            }

            fn typ(&self) -> &str {
                &self.typ
            }
        }
    )+};
}

versioned! {
    ReleasePayload => "release",
    MonitorPluginPayload => "monitorPlugin",
}

#[cfg(feature = "fake")]
versioned! {
    ManifestPayload => "manifest",
}

#[cfg(test)]
#[path = "signed_tests.rs"]
mod tests;
