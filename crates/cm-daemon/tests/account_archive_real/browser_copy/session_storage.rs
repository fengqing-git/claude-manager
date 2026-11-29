use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::super::{Result, failed};
use super::config::{ensure, owned_file};
use super::session_commands::MAX_SESSION_FILE;

pub(super) type Files = BTreeMap<String, Stamp>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Stamp {
    pub bytes: usize,
    pub sha256: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Snapshot {
    pub files: Files,
    pub backend: String,
    pub sqlite_nonce_matches: Option<usize>,
}

pub(super) fn selected(path: &str) -> bool {
    let Some(relative) = path.strip_prefix("browser/Default/") else {
        return false;
    };
    ["SessionStorage", "LocalStorage"].iter().any(|base| {
        relative == *base
            || ["-wal", "-shm", "-journal"]
                .iter()
                .any(|suffix| relative == format!("{base}{suffix}"))
    }) || ["Session Storage/", "Local Storage/"]
        .iter()
        .any(|base| relative.starts_with(base))
}

pub(super) fn stamp(bytes: &[u8]) -> Stamp {
    Stamp {
        bytes: bytes.len(),
        sha256: Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    }
}

fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let mut file = owned_file(path)?;
    let length = file
        .metadata()
        .map_err(|_| failed("storage_metadata"))?
        .len();
    ensure(length <= MAX_SESSION_FILE as u64, "storage_file_limit")?;
    let mut bytes = Zeroizing::new(Vec::new());
    Read::by_ref(&mut file)
        .take(MAX_SESSION_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("storage_file_read"))?;
    ensure(bytes.len() as u64 == length, "storage_file_changed")?;
    Ok(bytes)
}

fn legacy(root: &Path, path: &Path, files: &mut Files, depth: usize) -> Result<()> {
    ensure(
        files.len() < 10000 && depth < 128,
        "storage_file_count_limit",
    )?;
    let metadata = fs::symlink_metadata(path).map_err(|_| failed("storage_metadata"))?;
    ensure(
        !metadata.file_type().is_symlink() && metadata.uid() == nix::unistd::geteuid().as_raw(),
        "storage_unowned_or_linked",
    )?;
    if metadata.is_dir() {
        for item in fs::read_dir(path).map_err(|_| failed("storage_directory_read"))? {
            legacy(
                root,
                &item.map_err(|_| failed("storage_entry"))?.path(),
                files,
                depth + 1,
            )?;
        }
    } else {
        let relative = path
            .strip_prefix(root)
            .map_err(|_| failed("storage_path_escape"))?
            .to_str()
            .ok_or_else(|| failed("storage_path_encoding"))?;
        files.insert(format!("browser/{relative}"), stamp(&read(path)?));
    }
    Ok(())
}

fn nonce_matches(database: &Path, origin: &str, nonce: &str) -> Result<usize> {
    let db = Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|_| failed("storage_sqlite_open"))?;
    db.busy_timeout(Duration::from_secs(1))
        .map_err(|_| failed("storage_sqlite_timeout"))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
        .map_err(|_| failed("storage_sqlite_read_only"))?;
    let value: Vec<u8> = nonce.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM session_metadata m JOIN map_entries e ON m.map_id=e.map_id WHERE m.storage_key=?1 AND e.key=?2 AND e.value_compression_type=0 AND e.value=?3",
            params![origin.as_bytes(), b"cm-account-copy".as_slice(), value],
            |row| row.get(0),
        )
        .map_err(|_| failed("storage_sqlite_query"))?;
    ensure((1..=64).contains(&count), "storage_sqlite_nonce_missing")?;
    Ok(count as usize)
}

pub(super) fn snapshot(profile: &Path, owned_url: &str, nonce: &str) -> Result<Snapshot> {
    let mut files = Files::new();
    let directory = profile.join("Default");
    let temp = tempfile::tempdir().map_err(|_| failed("storage_private_copy"))?;
    let mut has_legacy = false;
    for name in ["Session Storage", "Local Storage"] {
        let path = directory.join(name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) => {
                ensure(metadata.is_dir(), "storage_legacy_not_directory")?;
                legacy(profile, &path, &mut files, 0)?;
                has_legacy |= name == "Session Storage";
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(failed("storage_metadata")),
        }
    }
    let mut has_sqlite = false;
    for base in ["SessionStorage", "LocalStorage"] {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let name = format!("{base}{suffix}");
            let path = directory.join(&name);
            match fs::symlink_metadata(&path) {
                Ok(metadata) => ensure(metadata.is_file(), "storage_sqlite_not_file")?,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(_) => return Err(failed("storage_metadata")),
            }
            let bytes = read(&path)?;
            files.insert(format!("browser/Default/{name}"), stamp(&bytes));
            let mut copy = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(temp.path().join(name))
                .map_err(|_| failed("storage_private_copy"))?;
            copy.write_all(&bytes)
                .map_err(|_| failed("storage_private_copy"))?;
            has_sqlite |= base == "SessionStorage" && suffix.is_empty();
        }
    }
    ensure(
        has_sqlite || has_legacy,
        "persistent_session_storage_missing",
    )?;
    ensure(!files.is_empty(), "persistent_session_storage_empty")?;
    ensure(
        has_sqlite
            || files
                .keys()
                .any(|path| path.starts_with("browser/Default/Session Storage/")),
        "persistent_session_storage_empty",
    )?;
    let matches = if has_sqlite {
        let url = url::Url::parse(owned_url).map_err(|_| failed("storage_owned_url"))?;
        let origin = format!("{}/", url.origin().ascii_serialization());
        Some(nonce_matches(
            &temp.path().join("SessionStorage"),
            &origin,
            nonce,
        )?)
    } else {
        None
    };
    Ok(Snapshot {
        files,
        backend: if has_sqlite {
            "sqlite"
        } else {
            "legacy-leveldb"
        }
        .into(),
        sqlite_nonce_matches: matches,
    })
}

#[cfg(test)]
#[path = "session_storage_tests.rs"]
mod tests;
