//! Signs plugin documents the way the server does.

use ed25519_dalek::SigningKey;
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::auth::signed::{MonitorPluginPayload, Signed, VERSION};

pub(crate) fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The payload of a plugin made of `zip` for the seats hashed as `hashes`.
pub(crate) fn payload(
    id: Uuid,
    name: &str,
    zip: &[u8],
    hashes: Vec<String>,
) -> MonitorPluginPayload {
    MonitorPluginPayload {
        v: VERSION,
        typ: "monitorPlugin".to_owned(),
        id,
        name: name.to_owned(),
        sha256: sha256(zip),
        size: zip.len() as u64,
        hashes,
        issued_at: Timestamp::now(),
    }
}

pub(crate) fn sign(
    payload: &MonitorPluginPayload,
    key_id: &str,
    key: &SigningKey,
) -> serde_json::Value {
    serde_json::to_value(Signed::sign(payload, key_id, key)).expect("documents serialize")
}
