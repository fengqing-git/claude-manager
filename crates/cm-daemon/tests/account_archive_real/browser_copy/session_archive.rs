use std::collections::HashSet;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use age::Decryptor;
use cm_model::InstanceId;
use cm_platform::BrowserEncryptionKey;
use serde::{Deserialize, Deserializer, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::super::{PASSWORD, Result, failed};
use super::config::{ensure, owned_file};
use super::profile_canary;
use super::session_commands::{MAX_SESSION_FILE, analyze, hex};
use super::session_storage;
use super::sessions::{Files, session_path};

const BLOCK: usize = 1024 * 1024;
const MAX_LOGICAL: u64 = 512 << 30;
const MAX_STORED: u64 = 256 << 30;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Inspection {
    pub files: Files,
    pub storage: session_storage::Files,
    pub canary: Option<profile_canary::Proof>,
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    platform: String,
    architecture: String,
    instance: Account,
    browser: Browser,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Account {
    id: InstanceId,
}

#[derive(Deserialize)]
struct Browser {
    encryption_version: u32,
    profile_format_version: u32,
    chromium_major: u32,
    profile_present: bool,
    #[serde(deserialize_with = "read_key")]
    key: BrowserEncryptionKey,
}

fn read_key<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BrowserEncryptionKey, D::Error> {
    let bytes = Zeroizing::new(<[u8; 32]>::deserialize(deserializer)?);
    Ok(BrowserEncryptionKey::from_bytes(*bytes))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    directory: bool,
    executable: bool,
    size: u64,
    content_hash: String,
    extents: Vec<Extent>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Extent {
    offset: u64,
    length: u32,
}

fn validate(manifest: &Manifest, expected: InstanceId) -> Result<()> {
    ensure(
        manifest.schema == 3
            && manifest.platform == "macos"
            && manifest.architecture == "aarch64"
            && manifest.instance.id == expected
            && manifest.browser.encryption_version == 1
            && manifest.browser.profile_format_version == 1
            && (156..=158).contains(&manifest.browser.chromium_major)
            && manifest.browser.profile_present
            && manifest.entries.len() <= 100000,
        "session_archive_manifest",
    )?;
    let (mut logical, mut stored, mut extents) = (0_u64, 0_u64, 0_usize);
    let mut paths = HashSet::new();
    for entry in &manifest.entries {
        ensure(
            !entry.path.is_empty()
                && entry.path.len() <= 4096
                && !entry.path.contains('\\')
                && !entry.path.chars().any(char::is_control)
                && entry
                    .path
                    .split('/')
                    .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
                && paths.insert(entry.path.to_lowercase()),
            "session_archive_path",
        )?;
        if entry.directory {
            ensure(
                entry.size == 0
                    && entry.extents.is_empty()
                    && entry.content_hash.is_empty()
                    && !entry.executable,
                "session_archive_directory",
            )?;
            continue;
        }
        ensure(
            entry.size <= MAX_LOGICAL
                && entry.content_hash.len() == 64
                && entry
                    .content_hash
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "session_archive_file",
        )?;
        logical = logical
            .checked_add(entry.size)
            .ok_or_else(|| failed("session_archive_size"))?;
        let mut end = 0;
        for extent in &entry.extents {
            let next = extent
                .offset
                .checked_add(u64::from(extent.length))
                .ok_or_else(|| failed("session_archive_extent"))?;
            ensure(
                extent.length > 0
                    && extent.length as usize <= BLOCK
                    && extent.offset >= end
                    && extent.offset % BLOCK as u64 == 0
                    && next <= entry.size
                    && (extent.length as usize == BLOCK || next == entry.size),
                "session_archive_extent",
            )?;
            end = next;
            stored = stored
                .checked_add(u64::from(extent.length))
                .ok_or_else(|| failed("session_archive_size"))?;
            extents += 1;
        }
    }
    ensure(
        logical <= MAX_LOGICAL && stored <= MAX_STORED && extents <= 1_000_000,
        "session_archive_limit",
    )
}

pub(super) fn inspect(
    path: &Path,
    expected: InstanceId,
    owned_url: &str,
    nonce: &str,
    canary_required: bool,
) -> Result<Inspection> {
    let file = owned_file(path)?;
    ensure(
        file.metadata()
            .map_err(|_| failed("session_archive_metadata"))?
            .len()
            <= MAX_STORED + MAX_STORED / 2048 + 16 * 1024 * 1024 + 8192,
        "session_archive_size",
    )?;
    let decryptor = Decryptor::new(file).map_err(|_| failed("session_archive_header"))?;
    ensure(
        decryptor.is_scrypt(),
        "session_archive_not_password_encrypted",
    )?;
    let mut identity = age::scrypt::Identity::new(PASSWORD.to_owned().into());
    identity.set_max_work_factor(20);
    let mut reader = decryptor
        .decrypt(std::iter::once(&identity as &dyn age::Identity))
        .map_err(|_| failed("session_archive_decryption"))?;
    decode(&mut reader, expected, owned_url, nonce, canary_required)
}

pub(super) fn decode(
    reader: &mut impl Read,
    expected: InstanceId,
    owned_url: &str,
    nonce: &str,
    canary_required: bool,
) -> Result<Inspection> {
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut magic = [0_u8; 8];
    reader
        .read_exact(&mut magic)
        .map_err(|_| failed("session_archive_magic"))?;
    ensure(&magic == b"CMACCT1\0", "session_archive_magic")?;
    let mut length = [0_u8; 4];
    reader
        .read_exact(&mut length)
        .map_err(|_| failed("session_archive_manifest_size"))?;
    let length = u32::from_be_bytes(length) as usize;
    ensure(
        (1..=16 * 1024 * 1024).contains(&length),
        "session_archive_manifest_size",
    )?;
    let mut json = Zeroizing::new(vec![0_u8; length]);
    reader
        .read_exact(&mut json)
        .map_err(|_| failed("session_archive_manifest_read"))?;
    let manifest: Manifest =
        serde_json::from_slice(&json).map_err(|_| failed("session_archive_manifest_json"))?;
    validate(&manifest, expected)?;
    let mut block = Zeroizing::new(vec![0_u8; BLOCK]);
    let mut result = Files::new();
    let mut storage = session_storage::Files::new();
    let mut canary = None;
    for entry in manifest.entries.iter().filter(|entry| !entry.directory) {
        let is_session = session_path(&entry.path);
        let is_canary = canary_required && entry.path == "browser/Local State";
        let is_storage = session_storage::selected(&entry.path);
        let selected = is_session || is_canary || is_storage;
        let mut contents = if selected {
            ensure(
                entry.size <= MAX_SESSION_FILE as u64,
                "session_archive_file_limit",
            )?;
            Some(Zeroizing::new(vec![0_u8; entry.size as usize]))
        } else {
            None
        };
        let mut hash = Sha256::new();
        hash.update(b"cm-account-sparse-v1\0");
        hash.update(entry.size.to_be_bytes());
        for extent in &entry.extents {
            ensure(Instant::now() < deadline, "session_archive_read_timeout")?;
            let bytes = &mut block[..extent.length as usize];
            reader
                .read_exact(bytes)
                .map_err(|_| failed("session_archive_extent_read"))?;
            ensure(
                bytes.iter().any(|byte| *byte != 0),
                "session_archive_zero_extent",
            )?;
            hash.update(extent.offset.to_be_bytes());
            hash.update(extent.length.to_be_bytes());
            hash.update(&*bytes);
            if let Some(contents) = &mut contents {
                let offset = extent.offset as usize;
                contents[offset..offset + bytes.len()].copy_from_slice(bytes);
            }
        }
        ensure(
            hex(&hash.finalize()) == entry.content_hash,
            "session_archive_content_hash",
        )?;
        if let Some(contents) = contents {
            if is_session {
                result.insert(
                    entry.path.clone(),
                    analyze(&contents, Some(&manifest.browser.key), owned_url, nonce)?,
                );
            } else if is_storage {
                storage.insert(entry.path.clone(), session_storage::stamp(&contents));
            } else {
                canary = Some(profile_canary::verify_json(
                    &contents,
                    &manifest.browser.key,
                    nonce,
                )?);
            }
        }
    }
    let mut trailing = [0_u8; 1];
    ensure(
        reader
            .read(&mut trailing)
            .map_err(|_| failed("session_archive_final_read"))?
            == 0,
        "session_archive_trailing",
    )?;
    ensure(!result.is_empty(), "session_archive_missing_records")?;
    ensure(
        !canary_required || canary.is_some(),
        "session_archive_canary_missing",
    )?;
    super::sessions::verify_owned(&result)?;
    Ok(Inspection {
        files: result,
        storage,
        canary,
    })
}
