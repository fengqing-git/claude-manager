//! The server's delivery endpoints (`/v1/deliveries`, `/v1/managed-accounts`): what they
//! answer, checked before anything acts on it. Decoding errors never repeat what came, since
//! answers hold passwords.

use cm_model::BackupPassword;
use cm_proto::ApiError;
use secrecy::SecretString;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

/// The largest copy the admin site takes.
pub(super) const MAX_SIZE: u64 = 50 << 30;
const MAX_DELIVERIES: usize = 100;
const MAX_FILE_NAME: usize = 255;

/// A pending delivery for this platform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Delivery {
    /// Canonical lowercase UUID; the only part of a delivery that names local files.
    pub(crate) id: String,
    pub(crate) platform: String,
    /// For people only: never a path.
    pub(crate) file_name: String,
    pub(crate) size: u64,
    pub(crate) sha256: [u8; 32],
}

#[derive(Deserialize)]
struct DeliveryList {
    deliveries: Vec<WireDelivery>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDelivery {
    id: String,
    platform: String,
    file_name: String,
    size: u64,
    sha256: String,
}

#[derive(Deserialize)]
struct Claimed {
    password: String,
}

impl Drop for Claimed {
    fn drop(&mut self) {
        self.password.zeroize();
    }
}

/// `POST /v1/deliveries/{id}/result`.
#[derive(Serialize)]
#[serde(tag = "status", rename_all_fields = "camelCase")]
pub(super) enum Outcome {
    #[serde(rename = "imported")]
    Imported {
        account_id: String,
        account_name: String,
    },
    #[serde(rename = "failed")]
    Failed { code: String },
}

/// `POST /v1/managed-accounts/{deliveryId}/proxy-applied`.
#[derive(Serialize)]
pub(super) struct ProxyApplied {
    pub(super) revision: u64,
}

fn malformed(what: &str) -> ApiError {
    ApiError::internal(format!("the server's {what} was not understood"))
}

/// The deliveries for `platform`, leaving out any whose details don't hold up.
pub(super) fn deliveries(bytes: &[u8], platform: &str) -> Result<Vec<Delivery>, ApiError> {
    let list: DeliveryList =
        serde_json::from_slice(bytes).map_err(|_| malformed("list of deliveries"))?;
    if list.deliveries.len() > MAX_DELIVERIES {
        return Err(malformed("list of deliveries"));
    }
    Ok(list
        .deliveries
        .into_iter()
        .filter_map(|wire| {
            let checked = delivery(wire, platform);
            if checked.is_none() {
                tracing::warn!("left out a delivery whose details are invalid");
            }
            checked
        })
        .collect())
}

fn delivery(wire: WireDelivery, platform: &str) -> Option<Delivery> {
    let id = canonical_id(&wire.id)?;
    if wire.platform != platform || !(1..=MAX_SIZE).contains(&wire.size) {
        return None;
    }
    let file_name = display_name(&wire.file_name)?;
    let sha256 = sha256(&wire.sha256)?;
    Some(Delivery {
        id,
        platform: wire.platform,
        file_name,
        size: wire.size,
        sha256,
    })
}

/// The archive password the claim gave.
pub(super) fn claimed(bytes: &[u8]) -> Result<BackupPassword, ApiError> {
    let claimed: Claimed =
        serde_json::from_slice(bytes).map_err(|_| malformed("answer to the claim"))?;
    if claimed.password.is_empty() {
        return Err(malformed("answer to the claim"));
    }
    let password = BackupPassword::from(SecretString::from(claimed.password.clone()));
    password
        .validate()
        .map_err(|_| malformed("answer to the claim"))?;
    Ok(password)
}

/// A UUID in its canonical form, or nothing.
pub(super) fn canonical_id(text: &str) -> Option<String> {
    let id = Uuid::try_parse(text).ok()?;
    (!id.is_nil()).then(|| id.hyphenated().to_string())
}

fn display_name(text: &str) -> Option<String> {
    let trimmed = text.trim();
    let is_valid = !trimmed.is_empty()
        && trimmed.chars().count() <= MAX_FILE_NAME
        && !trimmed.chars().any(char::is_control);
    is_valid.then(|| trimmed.to_owned())
}

fn sha256(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut digest = [0_u8; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(digest)
}

/// The answer's bytes, wiped once read.
pub(super) fn wiped(bytes: Vec<u8>) -> Zeroizing<Vec<u8>> {
    Zeroizing::new(bytes)
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret;
    use serde_json::json;

    use super::*;

    const ID: &str = "4F1C0D2E-0000-4000-8000-000000000001";
    const SHA: &str = "aa00000000000000000000000000000000000000000000000000000000000001";

    #[test]
    fn keeps_only_valid_deliveries_for_this_platform() {
        let answer = json!({"deliveries": [
            {"id": ID, "platform": "macos-arm64", "fileName": "Work 2026-11-16.cmaccount",
             "size": 123, "sha256": SHA, "createdAt": "2026-11-16T00:00:00Z"},
            {"id": ID, "platform": "windows-x64", "fileName": "a", "size": 1, "sha256": SHA},
            {"id": "../../etc", "platform": "macos-arm64", "fileName": "a", "size": 1, "sha256": SHA},
            {"id": ID, "platform": "macos-arm64", "fileName": "a", "size": 0, "sha256": SHA},
            {"id": ID, "platform": "macos-arm64", "fileName": "a", "size": MAX_SIZE + 1, "sha256": SHA},
            {"id": ID, "platform": "macos-arm64", "fileName": "a\u{7}", "size": 1, "sha256": SHA},
            {"id": ID, "platform": "macos-arm64", "fileName": "a", "size": 1, "sha256": "zz"},
        ]});
        let found = deliveries(answer.to_string().as_bytes(), "macos-arm64").unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, ID.to_lowercase());
        assert_eq!(found[0].file_name, "Work 2026-11-16.cmaccount");
        assert_eq!(found[0].sha256[31], 1);
        assert!(deliveries(b"{", "macos-arm64").is_err());
    }

    #[test]
    fn errors_never_repeat_the_answer() {
        let error = deliveries(
            br#"{"deliveries":[{"id":"secret-host.example"}]}"#,
            "macos-arm64",
        )
        .unwrap_err();
        assert!(!error.message.contains("secret-host"));
        let error = claimed(br#"{"password": 12345678901}"#).unwrap_err();
        assert!(!error.message.contains("12345678901"));
        assert!(claimed(br#"{"password": ""}"#).is_err());
        let password = claimed(br#"{"password": "correct horse"}"#).unwrap();
        assert_eq!(password.secret().expose_secret(), "correct horse");
    }

    #[test]
    fn results_have_the_documented_shape() {
        let imported = Outcome::Imported {
            account_id: "a".into(),
            account_name: "Work".into(),
        };
        assert_eq!(
            serde_json::to_value(&imported).unwrap(),
            json!({"status": "imported", "accountId": "a", "accountName": "Work"})
        );
        let failed = Outcome::Failed {
            code: "not_enough_disk".into(),
        };
        assert_eq!(
            serde_json::to_value(&failed).unwrap(),
            json!({"status": "failed", "code": "not_enough_disk"})
        );
    }
}
