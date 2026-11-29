use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use cm_platform::BrowserEncryptionKey;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::super::{Result, failed};
use super::config::{ensure, owned_file};
use super::session_commands::{MAX_SESSION_FILE, SessionFile, analyze};
use super::{session_archive, session_storage};

pub(super) type Files = BTreeMap<String, SessionFile>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Snapshot {
    pub session_storage: session_storage::Snapshot,
    pub files: Files,
}

pub(super) fn session_path(path: &str) -> bool {
    let parts: Vec<_> = path.split('/').collect();
    parts.len() == 4
        && parts[0] == "browser"
        && parts[1] == "Default"
        && matches!(parts[2], "Sessions" | "Sessions_Encrypted")
        && !parts[3].is_empty()
        && !matches!(parts[3], "." | "..")
        && !parts[3]
            .chars()
            .any(|value| value.is_control() || value == '\\')
}

pub(super) fn snapshot(
    profile: &Path,
    key: Option<&BrowserEncryptionKey>,
    owned_url: &str,
    nonce: &str,
) -> Result<Snapshot> {
    let mut files = Files::new();
    for name in ["Sessions", "Sessions_Encrypted"] {
        let directory = profile.join("Default").join(name);
        let metadata = match fs::symlink_metadata(&directory) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(failed("session_directory_metadata")),
        };
        ensure(metadata.is_dir(), "session_directory_invalid")?;
        for entry in fs::read_dir(&directory).map_err(|_| failed("session_directory_read"))? {
            let entry = entry.map_err(|_| failed("session_file_entry"))?;
            let path = format!(
                "browser/Default/{name}/{}",
                entry.file_name().to_string_lossy()
            );
            ensure(
                session_path(&path) && files.len() < 10000,
                "session_file_path",
            )?;
            let mut file = owned_file(&entry.path())?;
            ensure(
                file.metadata()
                    .map_err(|_| failed("session_file_metadata"))?
                    .len()
                    <= MAX_SESSION_FILE as u64,
                "session_file_limit",
            )?;
            let mut bytes = Zeroizing::new(Vec::new());
            file.by_ref()
                .take(MAX_SESSION_FILE as u64 + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| failed("session_file_read"))?;
            files.insert(path, analyze(&bytes, key, owned_url, nonce)?);
        }
    }
    ensure(!files.is_empty(), "persistent_session_files_missing")?;
    Ok(Snapshot {
        session_storage: session_storage::snapshot(profile, owned_url, nonce)?,
        files,
    })
}

fn same_files(source: &Files, target: &Files, allow_unknown_legacy: bool) -> Result<usize> {
    ensure(source.keys().eq(target.keys()), "session_file_set_changed")?;
    let mut decrypted = 0;
    for (name, old) in source {
        let new = &target[name];
        ensure(old.version == new.version, "session_file_version_changed")?;
        ensure(old.records == new.records, "session_record_count_changed")?;
        if old.version == 3 {
            ensure(old == new, "cleartext_session_file_changed")?;
        } else if let Some(commands) = &old.commands {
            ensure(
                new.commands.as_ref() == Some(commands),
                "encrypted_session_commands_changed",
            )?;
            decrypted += 1;
        } else {
            ensure(
                allow_unknown_legacy && new.commands.is_some(),
                "encrypted_session_commands_unverified",
            )?;
        }
    }
    Ok(decrypted)
}

pub(super) fn verify_owned(files: &Files) -> Result<()> {
    ensure(
        files
            .values()
            .filter_map(|file| file.commands.as_ref())
            .any(|commands| {
                commands.count > 0 && commands.contains_owned_url && commands.contains_owned_nonce
            }),
        "owned_page_missing_from_session_commands",
    )
}

pub(super) fn verify_export(
    source: &Snapshot,
    archived: &session_archive::Inspection,
) -> Result<()> {
    same_files(&source.files, &archived.files, true)?;
    ensure(
        source.session_storage.files == archived.storage,
        "archived_session_storage_changed",
    )?;
    verify_owned(&archived.files)
}

pub(super) fn verify_import(
    source: &Snapshot,
    archived: &session_archive::Inspection,
    target: &Snapshot,
) -> Result<Value> {
    verify_export(source, archived)?;
    ensure(
        source.session_storage == target.session_storage,
        "session_storage_copy_changed",
    )?;
    let decrypted = same_files(&archived.files, &target.files, false)?;
    verify_owned(&target.files)?;
    Ok(json!({
        "passed":true,"sessionStorageRawHashMatched":true,
        "sessionStorageBackend":source.session_storage.backend,
        "sessionStorageSqliteNonceMatches":source.session_storage.sqlite_nonce_matches,
        "cleartextFilesRawHashMatched":true,"encryptedFilesLogicalHashMatched":decrypted,
        "sourceEncryptedFilesDirectlyDecrypted":source.files.values().filter(|file|file.version==5&&file.commands.is_some()).count(),
        "legacyEncryptedFilesLinkedThroughArchive":source.files.values().filter(|file|file.version==5&&file.commands.is_none()).count(),
        "ownedUrlAndNoncePresent":true,"target":target
    }))
}
