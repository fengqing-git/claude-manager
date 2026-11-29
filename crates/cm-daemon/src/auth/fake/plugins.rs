//! Receiver plugins on the fake (`docs/receiver-plugins.md`): `GET /v1/monitoring` carries a
//! signed document for each plugin bound to at least one listed seat, and
//! `GET /v1/monitoring/plugins/{id}` hands out its zip, as the real server does.

use ed25519_dalek::SigningKey;
use serde_json::Value;
use uuid::Uuid;

use super::failure::Failure;
use super::http::Reply;
use super::monitoring::hash;
use super::state::{State, normalize_email};
use crate::auth::signed::{MonitorPluginPayload, Signed, VERSION};

/// A plugin a receiver uploaded, and the seats bound to that receiver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeMonitorPlugin {
    pub id: Uuid,
    pub name: String,
    pub zip: Vec<u8>,
    /// Seat addresses; only those also listed get it.
    pub mailboxes: Vec<String>,
}

/// A package with `install.sh` (and nothing else) at its root, as tests upload.
pub fn package(install: &str) -> Vec<u8> {
    crate::monitoring::plugins::package_testing::minimal(install)
}

/// `answer`, the list, with the plugins' documents added.
pub(super) fn add_to_list(
    answer: Reply,
    state: &State,
    key_id: &str,
    key: &SigningKey,
) -> Result<Reply, Failure> {
    let Reply::Json(body) = answer else {
        return Ok(answer);
    };
    let mut list: Value = serde_json::from_slice(&body)
        .map_err(|_| Failure::internal("the list could not be read back"))?;
    let salt = state.monitoring.salt();
    let documents: Vec<Value> = state
        .monitor_plugins
        .iter()
        .filter_map(|plugin| {
            let hashes: Vec<String> = plugin
                .mailboxes
                .iter()
                .map(|email| normalize_email(email))
                .filter(|email| state.monitoring.mailboxes.contains(email))
                .map(|email| hash(salt, &email))
                .collect();
            if hashes.is_empty() {
                return None;
            }
            let payload = MonitorPluginPayload {
                v: VERSION,
                typ: "monitorPlugin".to_owned(),
                id: plugin.id,
                name: plugin.name.clone(),
                sha256: digest(&plugin.zip),
                size: plugin.zip.len() as u64,
                hashes,
                issued_at: state.now(),
            };
            serde_json::to_value(Signed::sign(&payload, key_id, key)).ok()
        })
        .collect();
    if !documents.is_empty() {
        list["plugins"] = Value::Array(documents);
    }
    Reply::json(&list)
}

pub(super) fn download(state: &State, id: &str) -> Result<Reply, Failure> {
    let id = Uuid::parse_str(id).map_err(|_| Failure::not_found())?;
    state
        .monitor_plugins
        .iter()
        .find(|plugin| plugin.id == id)
        .map(|plugin| Reply::Package(plugin.zip.clone()))
        .ok_or_else(Failure::not_found)
}

fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
