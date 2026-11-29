use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

use aes_gcm::{Aes256Gcm, KeyInit, Nonce, aead::Aead};
use cm_model::InstanceId;
use cm_platform::BrowserEncryptionKey;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::PASSWORD;
use super::session_commands::{analyze, hex};
use super::{session_archive, sessions};

const URL: &str = "http://host.cm.localhost:12345/owned-nonce/app";
const NONCE: &str = "owned-nonce";

fn command() -> Vec<u8> {
    [vec![6], URL.as_bytes().to_vec()].concat()
}

fn encoded(version: u32, key: u8, iv: u8, commands: &[Vec<u8>]) -> Vec<u8> {
    let cipher = Aes256Gcm::new_from_slice(&[key; 32]).unwrap();
    let mut bytes = [b"SNSS".to_vec(), version.to_le_bytes().to_vec()].concat();
    for (index, command) in commands.iter().enumerate() {
        if version == 3 {
            bytes.extend((command.len() as u16).to_le_bytes());
            bytes.extend(command);
        } else {
            let mut nonce = [iv; 12];
            nonce[11] = index as u8;
            let encrypted = cipher
                .encrypt(&Nonce::from(nonce), command.as_slice())
                .unwrap();
            let value = [b"cm1".to_vec(), nonce.to_vec(), encrypted].concat();
            bytes.extend((value.len() as u32).to_le_bytes());
            bytes.extend(value);
        }
    }
    bytes
}

fn entry(path: &str, bytes: &[u8]) -> Value {
    let mut hash = Sha256::new();
    hash.update(b"cm-account-sparse-v1\0");
    hash.update((bytes.len() as u64).to_be_bytes());
    hash.update(0_u64.to_be_bytes());
    hash.update((bytes.len() as u32).to_be_bytes());
    hash.update(bytes);
    json!({"path":path,"directory":false,"executable":false,"size":bytes.len(),"content_hash":hex(&hash.finalize()),"extents":[{"offset":0,"length":bytes.len()}]})
}

fn archive(id: InstanceId, key: u8, files: &[(&str, Vec<u8>)]) -> (Value, Vec<u8>) {
    let manifest = json!({"schema":3,"platform":"macos","architecture":"aarch64","instance":{"id":id},"browser":{"encryption_version":1,"profile_format_version":1,"chromium_major":156,"profile_present":true,"key":vec![key;32]},"entries":files.iter().map(|(path,bytes)|entry(path,bytes)).collect::<Vec<_>>()});
    let mut payload = Vec::new();
    for (_, bytes) in files {
        payload.extend(bytes);
    }
    (manifest, payload)
}

fn wire(manifest: &Value, payload: &[u8]) -> Vec<u8> {
    let json = serde_json::to_vec(manifest).unwrap();
    [
        b"CMACCT1\0".to_vec(),
        (json.len() as u32).to_be_bytes().to_vec(),
        json,
        payload.to_vec(),
    ]
    .concat()
}

fn write(path: &std::path::Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

fn archived(snapshot: &sessions::Snapshot) -> session_archive::Inspection {
    session_archive::Inspection {
        files: snapshot.files.clone(),
        storage: snapshot.session_storage.files.clone(),
        canary: None,
    }
}

fn legacy_storage() -> super::session_storage::Snapshot {
    super::session_storage::Snapshot {
        files: BTreeMap::from([(
            "browser/Default/Session Storage/CURRENT".into(),
            super::session_storage::stamp(b"owned storage"),
        )]),
        backend: "legacy-leveldb".into(),
        sqlite_nonce_matches: None,
    }
}

#[test]
fn encrypted_session_commands_match_across_keys_but_reject_wrong_keys_and_changed_records() {
    let records = vec![vec![255], command()];
    let first = encoded(5, 1, 2, &records);
    let second = encoded(5, 3, 4, &records);
    let first = analyze(
        &first,
        Some(&BrowserEncryptionKey::from_bytes([1; 32])),
        URL,
        NONCE,
    )
    .unwrap();
    let second = analyze(
        &second,
        Some(&BrowserEncryptionKey::from_bytes([3; 32])),
        URL,
        NONCE,
    )
    .unwrap();
    assert_ne!(first.raw_sha256, second.raw_sha256);
    assert_eq!(first.commands, second.commands);
    let changed = encoded(5, 3, 4, &[command(), vec![255]]);
    let changed = analyze(
        &changed,
        Some(&BrowserEncryptionKey::from_bytes([3; 32])),
        URL,
        NONCE,
    )
    .unwrap();
    assert_ne!(first.commands, changed.commands);
    assert!(
        analyze(
            &encoded(5, 1, 2, &records),
            Some(&BrowserEncryptionKey::from_bytes([8; 32])),
            URL,
            NONCE
        )
        .is_err()
    );
    let mut truncated = encoded(5, 1, 2, &records);
    truncated.pop();
    assert!(
        analyze(
            &truncated,
            Some(&BrowserEncryptionKey::from_bytes([1; 32])),
            URL,
            NONCE
        )
        .is_err()
    );
}

#[test]
fn both_session_directories_are_checked_without_comparing_encrypted_bytes() {
    let root = tempfile::tempdir().unwrap();
    for name in ["Sessions", "Sessions_Encrypted", "Session Storage"] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root.path().join("Default").join(name))
            .unwrap();
    }
    write(
        &root.path().join("Default/Sessions/Session_1"),
        &encoded(3, 1, 2, &[command()]),
    );
    write(
        &root.path().join("Default/Sessions_Encrypted/Session_測試"),
        &encoded(5, 1, 2, &[command()]),
    );
    write(
        &root.path().join("Default/Session Storage/CURRENT"),
        b"owned storage",
    );
    let key = BrowserEncryptionKey::from_bytes([1; 32]);
    let source = sessions::snapshot(root.path(), Some(&key), URL, NONCE).unwrap();
    assert_eq!(source.files.len(), 2);
    let mut target = source.clone();
    target.files.insert(
        "browser/Default/Sessions_Encrypted/Session_測試".into(),
        analyze(
            &encoded(5, 3, 4, &[command()]),
            Some(&BrowserEncryptionKey::from_bytes([3; 32])),
            URL,
            NONCE,
        )
        .unwrap(),
    );
    assert!(sessions::verify_import(&source, &archived(&target), &target).is_ok());
    target
        .files
        .remove("browser/Default/Sessions_Encrypted/Session_測試");
    assert!(sessions::verify_import(&source, &archived(&source), &target).is_err());
}

#[test]
fn legacy_source_uses_archive_commands_without_claiming_global_key_access() {
    let mut legacy = [b"SNSS".to_vec(), 5_u32.to_le_bytes().to_vec()].concat();
    let fake_legacy_ciphertext = [b"v10".to_vec(), vec![0; 32]].concat();
    legacy.extend((fake_legacy_ciphertext.len() as u32).to_le_bytes());
    legacy.extend(fake_legacy_ciphertext);
    let source_file = analyze(&legacy, None, URL, NONCE).unwrap();
    assert!(source_file.commands.is_none());
    let path = "browser/Default/Sessions_Encrypted/Session_1".to_owned();
    let source = sessions::Snapshot {
        session_storage: legacy_storage(),
        files: BTreeMap::from([(path.clone(), source_file)]),
    };
    let target = sessions::Snapshot {
        session_storage: legacy_storage(),
        files: BTreeMap::from([(
            path,
            analyze(
                &encoded(5, 2, 3, &[command()]),
                Some(&BrowserEncryptionKey::from_bytes([2; 32])),
                URL,
                NONCE,
            )
            .unwrap(),
        )]),
    };
    let proof = sessions::verify_import(&source, &archived(&target), &target).unwrap();
    assert_eq!(proof["legacyEncryptedFilesLinkedThroughArchive"], 1);
    assert_eq!(proof["sourceEncryptedFilesDirectlyDecrypted"], 0);
    let mut missing = target.clone();
    missing
        .files
        .values_mut()
        .next()
        .unwrap()
        .commands
        .as_mut()
        .unwrap()
        .contains_owned_url = false;
    assert!(sessions::verify_import(&source, &archived(&missing), &missing).is_err());
    assert!(analyze(&encoded(5, 2, 3, &[command()]), None, URL, NONCE).is_err());
}

#[test]
fn sparse_archive_reader_authenticates_all_entries_and_only_returns_owned_sessions() {
    let id = InstanceId::generate();
    let (manifest, payload) = archive(
        id,
        7,
        &[
            ("keys/id_ed25519", b"not a session".to_vec()),
            (
                "browser/Default/Sessions_Encrypted/Session_1",
                encoded(5, 7, 9, &[command()]),
            ),
        ],
    );
    let result = session_archive::decode(
        &mut Cursor::new(wire(&manifest, &payload)),
        id,
        URL,
        NONCE,
        false,
    )
    .unwrap();
    assert_eq!(result.files.len(), 1);
    let mut corrupted = payload.clone();
    corrupted[0] ^= 1;
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&manifest, &corrupted)),
            id,
            URL,
            NONCE,
            false
        )
        .is_err()
    );
    let mut trailing = payload.clone();
    trailing.push(1);
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&manifest, &trailing)),
            id,
            URL,
            NONCE,
            false
        )
        .is_err()
    );
    let mut unsafe_path = manifest.clone();
    unsafe_path["entries"][1]["path"] = "browser/Default/Sessions_Encrypted/../escape".into();
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&unsafe_path, &payload)),
            id,
            URL,
            NONCE,
            false
        )
        .is_err()
    );
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&manifest, &payload)),
            InstanceId::generate(),
            URL,
            NONCE,
            false
        )
        .is_err()
    );
    let mut overlap = manifest;
    overlap["entries"][1]["extents"][0]["offset"] = 1.into();
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&overlap, &payload)),
            id,
            URL,
            NONCE,
            false
        )
        .is_err()
    );
}

#[test]
fn real_password_archive_is_streamed_without_extracting_account_or_key_files() {
    let root = tempfile::tempdir().unwrap();
    let id = InstanceId::generate();
    let (manifest, payload) = archive(
        id,
        5,
        &[(
            "browser/Default/Sessions_Encrypted/Session_1",
            encoded(5, 5, 6, &[command()]),
        )],
    );
    let mut recipient = age::scrypt::Recipient::new(PASSWORD.to_owned().into());
    recipient.set_work_factor(4);
    let encryptor =
        age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
            .unwrap();
    let mut encrypted = Vec::new();
    let mut writer = encryptor.wrap_output(&mut encrypted).unwrap();
    writer.write_all(&wire(&manifest, &payload)).unwrap();
    writer.finish().unwrap();
    let path = root.path().join("copy.cmaccount");
    write(&path, &encrypted);
    let before = fs::read(&path).unwrap();
    assert_eq!(
        session_archive::inspect(&path, id, URL, NONCE, false)
            .unwrap()
            .files
            .len(),
        1
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
    assert_eq!(before, fs::read(path).unwrap());
}

#[path = "session_canary_tests.rs"]
mod canary_tests;

#[path = "session_storage_archive_tests.rs"]
mod storage_archive_tests;
