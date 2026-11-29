//! Claude Desktop's keyring password travelling with a copy: in the account record, through
//! the encrypted stream, into the destination's secret store, and back out on rollback.

use std::fs;
use std::path::{Path, PathBuf};

use cm_model::{InstanceId, ProxyCredentials, ProxyId};
use cm_platform::{MemoryStore, SecretError, SecretStore};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::desktop_keyring::{self, DesktopKeyring};
use super::error::ArchiveError;
use super::format::Manifest;
use super::tests::{extracted_stage, fixture, password};
use super::{codec, commit, configuration, files};

const PASSWORD: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const OTHER: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

fn keyring() -> DesktopKeyring {
    DesktopKeyring::parse(PASSWORD).unwrap()
}

fn destination() -> (tempfile::TempDir, cm_store::Store, MemoryStore) {
    let data = tempfile::tempdir().unwrap();
    files::make_directory(&data.path().join("instances")).unwrap();
    let store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    (data, store, MemoryStore::new())
}

fn stored(secrets: &dyn SecretStore, id: InstanceId) -> Option<Vec<u8>> {
    secrets
        .desktop_keyring(&id.to_string())
        .unwrap()
        .map(|value| value.to_vec())
}

fn staging_is_empty(data: &Path) -> bool {
    fs::read_dir(data.join("account-archive-staging"))
        .unwrap()
        .next()
        .is_none()
}

#[test]
fn the_password_travels_in_the_account_record_and_odd_values_read_as_none() {
    let (_source, mut manifest) = fixture();
    manifest.desktop_keyring = Some(keyring());
    let value = serde_json::to_value(&manifest).unwrap();
    assert_eq!(value["instance"]["desktopKeyring"], PASSWORD);
    assert!(
        value.get("desktopKeyring").is_none(),
        "not a top-level field, which older Apps refuse"
    );
    serde_json::from_value::<cm_model::Instance>(value["instance"].clone())
        .expect("Apps without the field read the account record leniently");
    let back: Manifest = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(back.desktop_keyring.unwrap().as_str(), PASSWORD);
    for archived in [
        json!(PASSWORD.to_uppercase()),
        json!(&PASSWORD[1..]),
        json!(format!("{PASSWORD}0")),
        json!(format!("{}g", &PASSWORD[1..])),
        json!(7),
        json!(null),
        json!([PASSWORD]),
    ] {
        let mut changed = value.clone();
        changed["instance"]["desktopKeyring"] = archived.clone();
        let back: Manifest = serde_json::from_value(changed).unwrap();
        assert!(back.desktop_keyring.is_none(), "{archived}");
    }
    let mut older = value;
    older["instance"]
        .as_object_mut()
        .unwrap()
        .remove("desktopKeyring");
    let older: Manifest = serde_json::from_value(older).unwrap();
    assert!(older.desktop_keyring.is_none(), "a copy from before 0.1.45");
    let quiet = serde_json::to_value(&older).unwrap();
    assert!(quiet["instance"].get("desktopKeyring").is_none());
}

#[test]
fn the_password_never_shows_in_debug_output() {
    let shown = format!("{:?}", keyring());
    assert!(!shown.contains(PASSWORD));
    assert!(!shown.contains("0123"));
}

#[test]
fn an_encrypted_copy_round_trips_with_and_without_the_password() {
    for carried in [true, false] {
        let (source, mut manifest) = fixture();
        if carried {
            manifest.desktop_keyring = Some(keyring());
        }
        let output = tempfile::tempdir().unwrap();
        let path = output.path().join("account.cmaccount");
        codec::write(
            source.path(),
            &path,
            &manifest,
            &password(),
            false,
            4,
            &CancellationToken::new(),
        )
        .unwrap();
        let raw = fs::read(&path).unwrap();
        assert!(
            !raw.windows(PASSWORD.len())
                .any(|window| window == PASSWORD.as_bytes()),
            "only inside the encrypted stream"
        );
        let target = tempfile::tempdir().unwrap();
        let back = codec::read(
            &path,
            &password(),
            Some(target.path()),
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(
            back.desktop_keyring.as_ref().map(DesktopKeyring::as_str),
            carried.then_some(PASSWORD)
        );
    }
}

/// Imports the fixture (with the password when `carried`) into `data`.
fn import(
    data: &Path,
    store: &mut cm_store::Store,
    secrets: &dyn SecretStore,
    carried: bool,
) -> super::error::Result<commit::Applied> {
    let (source, mut manifest) = fixture();
    if carried {
        manifest.desktop_keyring = Some(keyring());
    }
    let stage = extracted_stage(source.path(), &manifest, data);
    commit::apply(store, secrets, &data.join("instances"), stage, manifest)
}

#[test]
fn an_import_stores_the_password_under_the_new_account_and_an_export_carries_it_again() {
    let (data, mut store, secrets) = destination();
    let applied = import(data.path(), &mut store, &secrets, true).unwrap();
    let id = applied.instance.id;
    assert_eq!(stored(&secrets, id).as_deref(), Some(PASSWORD.as_bytes()));
    assert!(staging_is_empty(data.path()), "the journal is gone");

    let collected = configuration::collect(&store, &secrets, id).unwrap();
    assert_eq!(collected.desktop_keyring.unwrap().as_str(), PASSWORD);

    let without = import(data.path(), &mut store, &secrets, false).unwrap();
    assert_eq!(stored(&secrets, without.instance.id), None);
    let collected = configuration::collect(&store, &secrets, without.instance.id).unwrap();
    assert!(
        collected.desktop_keyring.is_none(),
        "Claude Desktop was never opened"
    );
}

#[test]
fn an_export_leaves_a_damaged_password_behind() {
    let (data, mut store, secrets) = destination();
    let id = import(data.path(), &mut store, &secrets, false)
        .unwrap()
        .instance
        .id;
    secrets
        .set_desktop_keyring(&id.to_string(), b"not a password")
        .unwrap();
    let collected = configuration::collect(&store, &secrets, id).unwrap();
    assert!(collected.desktop_keyring.is_none());
    assert_eq!(
        stored(&secrets, id).as_deref(),
        Some(&b"not a password"[..]),
        "never changed"
    );
}

#[test]
fn a_password_already_stored_for_that_account_refuses_the_import_and_stays() {
    let (data, mut store, secrets) = destination();
    let (source, mut manifest) = fixture();
    manifest.desktop_keyring = Some(keyring());
    let id = manifest.instance.id;
    secrets
        .set_desktop_keyring(&id.to_string(), OTHER.as_bytes())
        .unwrap();
    let stage = extracted_stage(source.path(), &manifest, data.path());
    let refused = commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    );
    assert!(matches!(refused, Err(ArchiveError::Conflict)));
    assert_eq!(stored(&secrets, id).as_deref(), Some(OTHER.as_bytes()));
    assert!(store.list_instances().unwrap().is_empty());
    assert_eq!(
        fs::read_dir(data.path().join("instances")).unwrap().count(),
        0
    );
}

/// Memory secrets whose proxy credentials can't be stored, so an import fails after it stored
/// the keyring password.
#[derive(Default)]
struct ProxyRefused(MemoryStore);

impl SecretStore for ProxyRefused {
    fn proxy_credentials(&self, proxy: ProxyId) -> Result<Option<ProxyCredentials>, SecretError> {
        self.0.proxy_credentials(proxy)
    }
    fn set_proxy_credentials(&self, _: ProxyId, _: &ProxyCredentials) -> Result<(), SecretError> {
        Err(SecretError::Damaged)
    }
    fn delete_proxy_credentials(&self, proxy: ProxyId) -> Result<(), SecretError> {
        self.0.delete_proxy_credentials(proxy)
    }
    fn hidden_proxy(&self, proxy: ProxyId) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.hidden_proxy(proxy)
    }
    fn delete_hidden_proxy(&self, proxy: ProxyId) -> Result<(), SecretError> {
        self.0.delete_hidden_proxy(proxy)
    }
    fn check_access(&self) -> Result<(), SecretError> {
        Ok(())
    }
    fn mcp_secrets(&self, server: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.mcp_secrets(server)
    }
    fn set_mcp_secrets(&self, server: &str, value: &[u8]) -> Result<(), SecretError> {
        self.0.set_mcp_secrets(server, value)
    }
    fn delete_mcp_secrets(&self, server: &str) -> Result<(), SecretError> {
        self.0.delete_mcp_secrets(server)
    }
    fn desktop_keyring(&self, instance: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.desktop_keyring(instance)
    }
    fn set_desktop_keyring(&self, instance: &str, value: &[u8]) -> Result<(), SecretError> {
        self.0.set_desktop_keyring(instance, value)
    }
    fn delete_desktop_keyring(&self, instance: &str) -> Result<(), SecretError> {
        self.0.delete_desktop_keyring(instance)
    }
    fn session_secret(&self) -> Result<Option<Zeroizing<Vec<u8>>>, SecretError> {
        self.0.session_secret()
    }
    fn set_session_secret(&self, value: &[u8]) -> Result<(), SecretError> {
        self.0.set_session_secret(value)
    }
    fn delete_session_secret(&self) -> Result<(), SecretError> {
        self.0.delete_session_secret()
    }
}

#[test]
fn a_failed_import_removes_the_password_it_stored_and_publishes_nothing() {
    let (data, mut store, _) = destination();
    let secrets = ProxyRefused::default();
    let (source, mut manifest) = fixture();
    let proxy = super::transaction_tests::proxy();
    manifest.instance.proxy_id = Some(proxy.proxy.id);
    manifest.proxy = Some(proxy);
    manifest.desktop_keyring = Some(keyring());
    let id = manifest.instance.id;
    let stage = extracted_stage(source.path(), &manifest, data.path());
    let failed = commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    );
    assert!(failed.is_err());
    assert_eq!(stored(&secrets, id), None);
    assert!(store.list_instances().unwrap().is_empty());
    assert_eq!(
        fs::read_dir(data.path().join("instances")).unwrap().count(),
        0
    );
    assert!(staging_is_empty(data.path()));
}

/// An import cut short after publishing its folder, before its account was committed, with a
/// journal naming the password (stored for sure when `created`); `extra` changes the journal.
fn pending(data: &Path, id: InstanceId, created: bool, extra: serde_json::Value) -> PathBuf {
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
    let mut journal = json!({
        "schema": 1,
        "account": id,
        "proxy": null,
        "directory": identity,
        "desktop_keyring": desktop_keyring::digest(PASSWORD.as_bytes()),
        "desktop_keyring_created": created,
    });
    for (key, value) in extra.as_object().unwrap() {
        journal[key] = value.clone();
    }
    fs::write(
        stage.join("journal.json"),
        serde_json::to_vec(&journal).unwrap(),
    )
    .unwrap();
    files::rename_exclusive(&account, &data.join("instances").join(id.to_string())).unwrap();
    stage
}

#[test]
fn recovery_removes_a_stored_password_the_journal_owns_with_the_unfinished_account() {
    let (data, store, secrets) = destination();
    let id = InstanceId::generate();
    let unrelated = InstanceId::generate();
    secrets
        .set_desktop_keyring(&id.to_string(), PASSWORD.as_bytes())
        .unwrap();
    secrets
        .set_desktop_keyring(&unrelated.to_string(), PASSWORD.as_bytes())
        .unwrap();
    let stage = pending(data.path(), id, true, json!({}));
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert_eq!(stored(&secrets, id), None);
    assert_eq!(
        stored(&secrets, unrelated).as_deref(),
        Some(PASSWORD.as_bytes())
    );
    assert!(!data.path().join("instances").join(id.to_string()).exists());
    assert!(!stage.exists());
}

#[test]
fn recovery_keeps_a_changed_or_unconfirmed_password() {
    let (data, store, secrets) = destination();
    let id = InstanceId::generate();
    secrets
        .set_desktop_keyring(&id.to_string(), OTHER.as_bytes())
        .unwrap();
    let stage = pending(data.path(), id, true, json!({}));
    assert!(commit::recover(&store, &secrets, data.path()).is_err());
    assert_eq!(stored(&secrets, id).as_deref(), Some(OTHER.as_bytes()));
    assert!(stage.join("journal.json").exists(), "evidence stays");
    assert_eq!(
        fs::read(stage.join("account/preserved")).unwrap(),
        b"incomplete fixture import"
    );
    fs::remove_dir_all(&stage).unwrap();

    // Stored, but the journal never confirmed it: ownership is not guessed.
    let id = InstanceId::generate();
    secrets
        .set_desktop_keyring(&id.to_string(), PASSWORD.as_bytes())
        .unwrap();
    let stage = pending(data.path(), id, false, json!({}));
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert_eq!(stored(&secrets, id).as_deref(), Some(PASSWORD.as_bytes()));
    assert!(!data.path().join("instances").join(id.to_string()).exists());
    assert!(!stage.exists());
}

#[test]
fn recovery_of_a_committed_import_keeps_its_password() {
    let (data, mut store, secrets) = destination();
    let id = import(data.path(), &mut store, &secrets, true)
        .unwrap()
        .instance
        .id;
    // The journal of that import, as if cleanup stopped after the commit.
    let target = data.path().join("instances").join(id.to_string());
    let root = data.path().join("account-archive-staging");
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(&root)
        .unwrap()
        .keep();
    fs::write(
        stage.join("journal.json"),
        serde_json::to_vec(&json!({
            "schema": 1,
            "account": id,
            "proxy": null,
            "directory": files::directory_identity(&target).unwrap(),
            "desktop_keyring": desktop_keyring::digest(PASSWORD.as_bytes()),
            "desktop_keyring_created": true,
        }))
        .unwrap(),
    )
    .unwrap();
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert_eq!(stored(&secrets, id).as_deref(), Some(PASSWORD.as_bytes()));
    assert!(target.exists());
    assert!(!stage.exists());
}

#[test]
fn recovery_refuses_a_journal_with_a_malformed_password_digest() {
    let (data, store, secrets) = destination();
    for extra in [
        json!({"desktop_keyring": "not a digest"}),
        json!({"desktop_keyring": null, "desktop_keyring_created": true}),
    ] {
        let id = InstanceId::generate();
        let stage = pending(data.path(), id, true, extra.clone());
        assert!(
            commit::recover(&store, &secrets, data.path()).is_err(),
            "{extra}"
        );
        assert!(stage.join("journal.json").exists());
        fs::remove_dir_all(&stage).unwrap();
        fs::remove_dir_all(data.path().join("instances").join(id.to_string())).unwrap();
    }
}

#[test]
fn journals_without_a_password_read_as_before() {
    let (data, store, secrets) = destination();
    let id = InstanceId::generate();
    let stage = pending(
        data.path(),
        id,
        false,
        json!({"desktop_keyring": null, "desktop_keyring_created": false}),
    );
    // What an App before 0.1.45 wrote: neither field at all.
    let journal = stage.join("journal.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(&journal).unwrap()).unwrap();
    let object = value.as_object_mut().unwrap();
    object.remove("desktop_keyring");
    object.remove("desktop_keyring_created");
    fs::write(&journal, serde_json::to_vec(&value).unwrap()).unwrap();
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert!(!stage.exists());
    assert!(!data.path().join("instances").join(id.to_string()).exists());
}
