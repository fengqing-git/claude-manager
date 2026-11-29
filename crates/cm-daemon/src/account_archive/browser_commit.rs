use cm_model::BrowserKeyId;
use cm_platform::{BrowserEncryptionKey, SecretStore};
use sha2::{Digest, Sha256};

use super::error::{Result, require};

pub(super) fn digest(key: &BrowserEncryptionKey) -> String {
    let mut digest = Sha256::new();
    digest.update(b"cm-account-browser-key-v1\0");
    digest.update(key.as_bytes());
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn verify(secrets: &dyn SecretStore, id: BrowserKeyId, expected: &str) -> Result<()> {
    require(
        secrets
            .browser_key(id)?
            .as_ref()
            .is_some_and(|key| digest(key) == expected),
        "imported browser key is missing or changed",
    )
}

pub(super) fn rollback(secrets: &dyn SecretStore, id: BrowserKeyId, expected: &str) -> Result<()> {
    require(
        secrets.delete_browser_key_if(id, &|key| digest(key) == expected)?,
        "browser key ownership changed",
    )
}
