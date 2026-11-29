use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use cm_platform::BrowserEncryptionKey;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::super::{Result, failed};
use super::config::ensure;

pub(super) const MAX_SESSION_FILE: usize = 256 * 1024 * 1024;
const MAX_COMMAND: usize = u16::MAX as usize;
const MAX_RECORDS: usize = 1_000_000;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Commands {
    pub sha256: String,
    pub count: usize,
    pub contains_owned_url: bool,
    pub contains_owned_nonce: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SessionFile {
    pub version: u32,
    pub bytes: usize,
    pub records: usize,
    pub raw_sha256: String,
    pub commands: Option<Commands>,
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn analyze(
    bytes: &[u8],
    key: Option<&BrowserEncryptionKey>,
    owned_url: &str,
    nonce: &str,
) -> Result<SessionFile> {
    ensure(
        (8..=MAX_SESSION_FILE).contains(&bytes.len()) && &bytes[..4] == b"SNSS",
        "session_file_header",
    )?;
    let version = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
    ensure(matches!(version, 3 | 5), "session_file_version")?;
    ensure(
        !owned_url.is_empty() && !nonce.is_empty(),
        "session_owned_identity",
    )?;
    let cipher = key
        .map(|key| Aes256Gcm::new_from_slice(key.as_bytes()))
        .transpose()
        .map_err(|_| failed("session_cipher_key"))?;
    let mut offset = 8_usize;
    let mut count = 0_usize;
    let mut hash = Sha256::new();
    hash.update(b"cm-session-commands-v1\0");
    let (mut contains_owned_url, mut contains_owned_nonce) = (false, false);
    while offset < bytes.len() {
        let prefix = if version == 3 { 2 } else { 4 };
        ensure(
            bytes.len() - offset >= prefix,
            "session_command_length_truncated",
        )?;
        let length = if version == 3 {
            u16::from_le_bytes(bytes[offset..offset + 2].try_into().unwrap()) as usize
        } else {
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize
        };
        offset += prefix;
        ensure(
            length > 0 && length <= MAX_COMMAND + 31 && length <= bytes.len() - offset,
            "session_command_size",
        )?;
        let record = &bytes[offset..offset + length];
        offset += length;
        count += 1;
        ensure(count <= MAX_RECORDS, "session_command_limit")?;
        let decrypted = if version == 5 {
            if let Some(cipher) = &cipher {
                ensure(length >= 32, "session_ciphertext_size")?;
                ensure(record.starts_with(b"cm1"), "session_ciphertext_provider")?;
                let nonce: [u8; 12] = record[3..15].try_into().unwrap();
                Some(Zeroizing::new(
                    cipher
                        .decrypt(&Nonce::from(nonce), &record[15..])
                        .map_err(|_| failed("session_decryption_failed"))?,
                ))
            } else {
                ensure(
                    record.len() >= 19
                        && record.starts_with(b"v10")
                        && (record.len() - 3).is_multiple_of(16),
                    "legacy_session_ciphertext_provider",
                )?;
                None
            }
        } else {
            None
        };
        let plaintext = if version == 3 {
            Some(record)
        } else {
            decrypted.as_deref().map(Vec::as_slice)
        };
        if let Some(plaintext) = plaintext {
            ensure(
                !plaintext.is_empty() && plaintext.len() <= MAX_COMMAND,
                "session_plaintext_size",
            )?;
            hash.update((plaintext.len() as u32).to_le_bytes());
            hash.update(plaintext);
            contains_owned_url |= plaintext
                .windows(owned_url.len())
                .any(|part| part == owned_url.as_bytes());
            contains_owned_nonce |= plaintext
                .windows(nonce.len())
                .any(|part| part == nonce.as_bytes());
        }
    }
    let commands = (version == 3 || cipher.is_some()).then(|| Commands {
        sha256: hex(&hash.finalize()),
        count,
        contains_owned_url,
        contains_owned_nonce,
    });
    Ok(SessionFile {
        version,
        bytes: bytes.len(),
        records: count,
        raw_sha256: hex(&Sha256::digest(bytes)),
        commands,
    })
}
