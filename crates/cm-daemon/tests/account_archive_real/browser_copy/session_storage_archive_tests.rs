use super::*;
use crate::browser_copy::session_storage;

#[test]
fn archive_storage_set_and_sidecar_bytes_must_match_source_and_target() {
    let id = InstanceId::generate();
    let name = "browser/Default/Sessions_Encrypted/Session_1";
    let bytes = encoded(5, 7, 9, &[command()]);
    let mut source = sessions::Snapshot {
        session_storage: legacy_storage(),
        files: BTreeMap::from([(
            name.into(),
            analyze(
                &bytes,
                Some(&BrowserEncryptionKey::from_bytes([7; 32])),
                URL,
                NONCE,
            )
            .unwrap(),
        )]),
    };
    let storage_path = "browser/Default/SessionStorage";
    let sidecar = "browser/Default/SessionStorage-wal";
    source.session_storage.files = BTreeMap::from([
        (storage_path.into(), session_storage::stamp(b"owned sqlite")),
        (sidecar.into(), session_storage::stamp(b"owned wal")),
    ]);
    let (manifest, payload) = archive(
        id,
        7,
        &[
            (name, bytes),
            (storage_path, b"owned sqlite".to_vec()),
            (sidecar, b"owned wal".to_vec()),
        ],
    );
    let mut inspection = session_archive::decode(
        &mut Cursor::new(wire(&manifest, &payload)),
        id,
        URL,
        NONCE,
        false,
    )
    .unwrap();
    assert!(sessions::verify_import(&source, &inspection, &source).is_ok());
    inspection.storage.get_mut(sidecar).unwrap().sha256 = "changed".into();
    assert!(sessions::verify_export(&source, &inspection).is_err());
    inspection.storage.remove(sidecar);
    assert!(sessions::verify_export(&source, &inspection).is_err());
}
