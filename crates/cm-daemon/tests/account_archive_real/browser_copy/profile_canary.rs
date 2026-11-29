use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use base64::Engine;
use cm_platform::BrowserEncryptionKey;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::super::{Result, failed};
use super::config::{ensure, owned_file};
use super::session_commands::hex;

const LIMIT: u64 = 16 * 1024 * 1024;
const PREFIX: &str = "/sync/encryption_bootstrap_token_per_account/";

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Proof {
    plaintext_sha256: String,
    bytes: usize,
}

fn plaintext(nonce: &str) -> String {
    format!("CM_ARCHIVE_LOCAL_STATE_CANARY:{nonce}")
}

fn name(nonce: &str) -> String {
    format!("cm_archive_fixture_{nonce}")
}

fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let mut file = owned_file(path)?;
    ensure(
        file.metadata()
            .map_err(|_| failed("canary_metadata"))?
            .len()
            <= LIMIT,
        "canary_file_limit",
    )?;
    let mut bytes = Zeroizing::new(Vec::new());
    Read::by_ref(&mut file)
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("canary_read"))?;
    ensure(bytes.len() as u64 <= LIMIT, "canary_file_limit")?;
    Ok(bytes)
}

fn encrypted(key: &BrowserEncryptionKey, nonce: &str) -> Result<String> {
    let cipher = Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| failed("canary_key"))?;
    let mut iv = [0_u8; 12];
    getrandom::fill(&mut iv).map_err(|_| failed("canary_random"))?;
    let value = Zeroizing::new(plaintext(nonce));
    let encrypted = cipher
        .encrypt(&Nonce::from(iv), value.as_bytes())
        .map_err(|_| failed("canary_encrypt"))?;
    let bytes = [b"cm1".as_slice(), &iv, &encrypted].concat();
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

pub(super) fn inject(profile: &Path, key: &BrowserEncryptionKey, nonce: &str) -> Result<Proof> {
    let path = profile.join("Local State");
    let bytes = read(&path)?;
    let mut state: Value = serde_json::from_slice(&bytes).map_err(|_| failed("canary_json"))?;
    let root = state.as_object_mut().ok_or_else(|| failed("canary_root"))?;
    let sync = root
        .entry("sync")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| failed("canary_sync"))?;
    let per_account = sync
        .entry("encryption_bootstrap_token_per_account")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(|| failed("canary_accounts"))?;
    ensure(
        !per_account.contains_key(&name(nonce)),
        "canary_already_exists",
    )?;
    // This profile-only preference is inert in Local State, but uses the existing crypto format.
    per_account.insert(name(nonce), encrypted(key, nonce)?.into());
    let output = Zeroizing::new(serde_json::to_vec(&state).map_err(|_| failed("canary_encode"))?);
    let mut temporary =
        tempfile::NamedTempFile::new_in(profile).map_err(|_| failed("canary_temporary"))?;
    temporary
        .write_all(&output)
        .map_err(|_| failed("canary_write"))?;
    temporary
        .as_file()
        .sync_all()
        .map_err(|_| failed("canary_sync_file"))?;
    temporary
        .persist(&path)
        .map_err(|_| failed("canary_replace"))?;
    File::open(profile)
        .and_then(|file| file.sync_all())
        .map_err(|_| failed("canary_sync_directory"))?;
    verify(profile, key, nonce)
}

pub(super) fn verify(profile: &Path, key: &BrowserEncryptionKey, nonce: &str) -> Result<Proof> {
    verify_json(&read(&profile.join("Local State"))?, key, nonce)
}

pub(super) fn verify_json(bytes: &[u8], key: &BrowserEncryptionKey, nonce: &str) -> Result<Proof> {
    ensure(bytes.len() as u64 <= LIMIT, "canary_file_limit")?;
    let state: Value = serde_json::from_slice(bytes).map_err(|_| failed("canary_json"))?;
    let encoded = state
        .pointer(&format!("{PREFIX}{}", name(nonce)))
        .and_then(Value::as_str)
        .ok_or_else(|| failed("canary_missing"))?;
    let encrypted = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| failed("canary_base64"))?;
    ensure(
        encrypted.len() >= 32 && encrypted.starts_with(b"cm1"),
        "canary_ciphertext",
    )?;
    let cipher = Aes256Gcm::new_from_slice(key.as_bytes()).map_err(|_| failed("canary_key"))?;
    let iv: [u8; 12] = encrypted[3..15].try_into().unwrap();
    let value = Zeroizing::new(
        cipher
            .decrypt(&Nonce::from(iv), &encrypted[15..])
            .map_err(|_| failed("canary_decrypt"))?,
    );
    let expected = Zeroizing::new(plaintext(nonce));
    ensure(
        value.as_slice() == expected.as_bytes(),
        "canary_value_changed",
    )?;
    Ok(Proof {
        plaintext_sha256: hex(&Sha256::digest(&*value)),
        bytes: value.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn inert_local_state_canary_preserves_other_values_and_requires_the_correct_key() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("Local State");
        std::fs::write(&path, br#"{"unrelated":{"keep":true}}"#).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let key = BrowserEncryptionKey::from_bytes([19; 32]);
        let proof = inject(root.path(), &key, "own_nonce").unwrap();
        assert_eq!(proof, verify(root.path(), &key, "own_nonce").unwrap());
        let bytes = std::fs::read(&path).unwrap();
        let state: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(state["unrelated"]["keep"], true);
        assert!(!String::from_utf8_lossy(&bytes).contains("CM_ARCHIVE_LOCAL_STATE_CANARY"));
        assert!(
            verify(
                root.path(),
                &BrowserEncryptionKey::from_bytes([20; 32]),
                "own_nonce"
            )
            .is_err()
        );
        assert!(verify(root.path(), &key, "wrong_nonce").is_err());
        assert!(inject(root.path(), &key, "own_nonce").is_err());
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}
