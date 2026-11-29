use std::os::unix::fs::{PermissionsExt, symlink};

use super::*;

const ORIGIN: &str = "http://host.cm.localhost:12345/";
const URL: &str = "http://host.cm.localhost:12345/owned/app";
const NONCE: &str = "owned-session-nonce";

fn database(profile: &Path, wal: bool) -> Connection {
    let directory = profile.join("Default");
    fs::create_dir_all(&directory).unwrap();
    let path = directory.join("SessionStorage");
    let db = Connection::open(&path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    if wal {
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;")
            .unwrap();
    }
    db.execute_batch("CREATE TABLE session_metadata(session_id TEXT NOT NULL,storage_key BLOB NOT NULL,map_id INTEGER NOT NULL,PRIMARY KEY(session_id,storage_key)) WITHOUT ROWID;
        CREATE TABLE map_entries(map_id INTEGER NOT NULL,value_compression_type INTEGER NOT NULL,key BLOB NOT NULL,value BLOB NOT NULL,PRIMARY KEY(map_id,key)) WITHOUT ROWID;").unwrap();
    db.execute(
        "INSERT INTO session_metadata VALUES('owned-session',?1,1)",
        [ORIGIN.as_bytes()],
    )
    .unwrap();
    let value: Vec<u8> = NONCE.encode_utf16().flat_map(u16::to_le_bytes).collect();
    db.execute(
        "INSERT INTO map_entries VALUES(1,0,?1,?2)",
        params![b"cm-account-copy".as_slice(), value],
    )
    .unwrap();
    db
}

#[test]
fn sqlite_layout_proves_the_exact_origin_key_and_utf16_nonce_without_changing_source() {
    let root = tempfile::tempdir().unwrap();
    drop(database(root.path(), false));
    let path = root.path().join("Default/SessionStorage");
    let before = fs::read(&path).unwrap();
    let proof = snapshot(root.path(), URL, NONCE).unwrap();
    assert_eq!(proof.backend, "sqlite");
    assert_eq!(proof.sqlite_nonce_matches, Some(1));
    assert_eq!(
        proof.files["browser/Default/SessionStorage"],
        stamp(&before)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(snapshot(root.path(), "http://host.cm.localhost:12346/other", NONCE).is_err());
    assert!(snapshot(root.path(), URL, "different").is_err());
}

#[test]
fn sqlite_wal_and_legacy_files_are_both_preserved_and_missing_storage_is_not_empty() {
    let root = tempfile::tempdir().unwrap();
    assert!(snapshot(root.path(), URL, NONCE).is_err());
    let db = database(root.path(), true);
    let legacy = root.path().join("Default/Session Storage");
    fs::create_dir(&legacy).unwrap();
    fs::write(legacy.join("CURRENT"), b"owned old layout").unwrap();
    let wal_path = root.path().join("Default/SessionStorage-wal");
    let before = fs::read(&wal_path).unwrap();
    let proof = snapshot(root.path(), URL, NONCE).unwrap();
    assert!(
        proof
            .files
            .contains_key("browser/Default/SessionStorage-wal")
    );
    assert!(
        proof
            .files
            .contains_key("browser/Default/SessionStorage-shm")
    );
    assert!(
        proof
            .files
            .contains_key("browser/Default/Session Storage/CURRENT")
    );
    assert_eq!(fs::read(wal_path).unwrap(), before);
    drop(db);
}

#[test]
fn storage_paths_are_exact_and_links_never_become_portable_files() {
    assert!(selected("browser/Default/SessionStorage-wal"));
    assert!(selected("browser/Default/LocalStorage-journal"));
    assert!(selected("browser/Default/Session Storage/CURRENT"));
    assert!(!selected("browser/Default/SessionStorage-extra"));
    assert!(!selected("browser/Other/SessionStorage"));
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("Default")).unwrap();
    symlink("outside", root.path().join("Default/SessionStorage")).unwrap();
    assert!(snapshot(root.path(), URL, NONCE).is_err());
}

#[test]
fn an_empty_legacy_session_directory_is_not_proven_by_unrelated_local_storage() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("Default/Session Storage")).unwrap();
    fs::create_dir_all(root.path().join("Default/Local Storage")).unwrap();
    fs::write(
        root.path().join("Default/Local Storage/CURRENT"),
        b"unrelated",
    )
    .unwrap();
    assert!(snapshot(root.path(), URL, NONCE).is_err());
}
