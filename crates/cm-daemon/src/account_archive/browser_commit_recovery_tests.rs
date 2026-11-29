use std::fs;
use std::path::Path;

use cm_model::{BrowserKeyId, InstanceId};
use cm_platform::{BrowserEncryptionKey, SecretStore};

use super::super::{browser_commit, commit, files};
use super::destination;

pub(super) fn pending(
    data: &Path,
    id: InstanceId,
    key_id: BrowserKeyId,
    key: &BrowserEncryptionKey,
    created: bool,
) -> std::path::PathBuf {
    let root = data.join("account-archive-staging");
    files::make_directory(&root).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(root)
        .unwrap()
        .keep();
    let account = stage.join("account");
    files::make_directory(&account).unwrap();
    fs::write(account.join("preserved"), b"incomplete fixture import").unwrap();
    let identity = files::directory_identity(&account).unwrap();
    fs::write(stage.join("journal.json"), serde_json::to_vec(&serde_json::json!({
        "schema":2,"account":id,"proxy":null,"directory":identity,"browser_key":browser_commit::digest(key),"browser_key_id":key_id,"browser_key_created":created
    })).unwrap()).unwrap();
    files::rename_exclusive(&account, &data.join("instances").join(id.to_string())).unwrap();
    stage
}

#[test]
fn journal_v2_recovery_removes_only_the_owned_uncommitted_key_and_files() {
    let (data, store, secrets) = destination();
    let id = InstanceId::generate();
    let unrelated = BrowserKeyId::generate();
    let key_id = BrowserKeyId::generate();
    let key = BrowserEncryptionKey::from_bytes([53; 32]);
    secrets.insert_browser_key(key_id, &key).unwrap();
    secrets
        .insert_browser_key(unrelated, &BrowserEncryptionKey::from_bytes([71; 32]))
        .unwrap();
    let stage = pending(data.path(), id, key_id, &key, true);
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert!(secrets.browser_key(key_id).unwrap().is_none());
    assert_eq!(
        secrets.browser_key(unrelated).unwrap().unwrap().as_bytes(),
        &[71; 32]
    );
    assert!(!data.path().join("instances").join(id.to_string()).exists());
    assert!(!stage.exists());
}

#[test]
fn rollback_checks_ownership_and_deletes_as_one_store_operation() {
    let secrets = super::faulty::Secrets::conditional_only();
    let key_id = BrowserKeyId::generate();
    let key = BrowserEncryptionKey::from_bytes([53; 32]);
    let other = BrowserEncryptionKey::from_bytes([179; 32]);
    secrets.insert_browser_key(key_id, &key).unwrap();
    assert!(browser_commit::rollback(&secrets, key_id, &browser_commit::digest(&other)).is_err());
    assert_eq!(
        secrets.browser_key(key_id).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    browser_commit::rollback(&secrets, key_id, &browser_commit::digest(&key)).unwrap();
    assert!(secrets.browser_key(key_id).unwrap().is_none());
    browser_commit::rollback(&secrets, key_id, &browser_commit::digest(&key)).unwrap();
}

#[test]
fn journal_v2_recovery_refuses_to_delete_a_replaced_key_and_preserves_evidence() {
    let (data, store, secrets) = destination();
    let id = InstanceId::generate();
    let key_id = BrowserKeyId::generate();
    let stage = pending(
        data.path(),
        id,
        key_id,
        &BrowserEncryptionKey::from_bytes([53; 32]),
        true,
    );
    secrets
        .insert_browser_key(key_id, &BrowserEncryptionKey::from_bytes([179; 32]))
        .unwrap();
    assert!(commit::recover(&store, &secrets, data.path()).is_err());
    assert_eq!(
        secrets.browser_key(key_id).unwrap().unwrap().as_bytes(),
        &[179; 32]
    );
    assert!(stage.join("journal.json").exists());
    assert_eq!(
        fs::read(stage.join("account/preserved")).unwrap(),
        b"incomplete fixture import"
    );
}

#[test]
fn recovery_keeps_unconfirmed_key_and_a_later_import_uses_another_reference() {
    let (data, mut store, secrets) = destination();
    let id = InstanceId::generate();
    let key_id = BrowserKeyId::generate();
    let key = BrowserEncryptionKey::from_bytes([93; 32]);
    let stage = pending(data.path(), id, key_id, &key, false);
    secrets.insert_browser_key(key_id, &key).unwrap();
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert_eq!(
        secrets.browser_key(key_id).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert!(!stage.exists());
    let (source, mut manifest) = super::fixture();
    manifest.instance.id = id;
    let stage = super::tests::extracted_stage(source.path(), &manifest, data.path());
    commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    )
    .unwrap();
    let fresh_id = store
        .browser_identity(id)
        .unwrap()
        .encryption_key_id
        .unwrap();
    assert_ne!(fresh_id, key_id);
    assert_eq!(
        secrets.browser_key(key_id).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert_eq!(
        secrets.browser_key(fresh_id).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
}

#[test]
fn recovery_never_deletes_a_reference_used_by_another_account() {
    let (data, mut store, secrets) = destination();
    let (source, manifest) = super::fixture();
    let existing_id = manifest.instance.id;
    let stage = super::tests::extracted_stage(source.path(), &manifest, data.path());
    commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    )
    .unwrap();
    let key_id = store
        .browser_identity(existing_id)
        .unwrap()
        .encryption_key_id
        .unwrap();
    let key = secrets.browser_key(key_id).unwrap().unwrap();
    let foreign_id = InstanceId::generate();
    let stage = pending(data.path(), foreign_id, key_id, &key, true);
    assert!(commit::recover(&store, &secrets, data.path()).is_err());
    assert_eq!(
        secrets.browser_key(key_id).unwrap().unwrap().as_bytes(),
        key.as_bytes()
    );
    assert!(store.instance(existing_id).unwrap().is_some());
    assert!(
        data.path()
            .join("instances")
            .join(existing_id.to_string())
            .exists()
    );
    assert!(stage.join("journal.json").exists());
}
