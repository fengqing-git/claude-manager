#![cfg(any(target_os = "macos", windows))]

use std::fs;
use std::path::Path;

use cm_model::{BrowserKeyId, InstanceId, ProxyId};
use cm_platform::{BrowserEncryptionKey, MemoryStore, SecretStore};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::browser_metadata::{ArchivedBrowser, CHROMIUM_MAJOR, PROFILE_FORMAT_VERSION};
use super::format::{ArchivedProxy, Manifest};
use super::{browser_snapshot, codec, commit, files, tests};

#[path = "browser_commit_test_secrets.rs"]
mod faulty;
#[path = "browser_commit_recovery_tests.rs"]
mod recovery;

fn fixture() -> (tempfile::TempDir, Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 3;
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([81; 32]),
        algorithm_version: cm_store::BROWSER_FINGERPRINT_VERSION,
        encryption_version: cm_store::BROWSER_ENCRYPTION_VERSION,
        key: BrowserEncryptionKey::from_bytes([93; 32]),
        profile_present: false,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    (source, manifest)
}

fn destination() -> (tempfile::TempDir, cm_store::Store, MemoryStore) {
    let data = tempfile::tempdir().unwrap();
    files::make_directory(&data.path().join("instances")).unwrap();
    let store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    (data, store, MemoryStore::new())
}

fn imported_key(
    store: &cm_store::Store,
    secrets: &dyn SecretStore,
    id: InstanceId,
) -> BrowserEncryptionKey {
    let key_id = store
        .browser_identity(id)
        .unwrap()
        .encryption_key_id
        .unwrap();
    secrets.browser_key(key_id).unwrap().unwrap()
}

fn copied_stage(
    source: &Path,
    manifest: &Manifest,
    data: &Path,
    snapshot: &browser_snapshot::Snapshot,
) -> tempfile::TempDir {
    let staging = data.join("account-archive-staging");
    files::make_directory(&staging).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(staging)
        .unwrap();
    files::make_directory(&stage.path().join("account")).unwrap();
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("test.cmaccount");
    let token = CancellationToken::new();
    codec::write_with_browser(
        source,
        &archive,
        manifest,
        &tests::password(),
        false,
        4,
        &token,
        Some(snapshot),
        &super::progress::Progress::silent(),
    )
    .unwrap();
    codec::read(
        &archive,
        &tests::password(),
        Some(&stage.path().join("account")),
        &token,
    )
    .unwrap();
    stage
}

#[test]
fn imports_and_reexports_both_algorithms_without_upgrading_the_identity() {
    for version in [1, 2] {
        let (source, mut manifest) = fixture();
        manifest.browser.as_mut().unwrap().algorithm_version = version;
        let id = manifest.instance.id;
        let (data, mut store, secrets) = destination();
        let stage = tests::extracted_stage(source.path(), &manifest, data.path());
        commit::apply(
            &mut store,
            &secrets,
            &data.path().join("instances"),
            stage,
            manifest,
        )
        .unwrap();
        drop(store);
        let store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
        let identity = store.browser_identity(id).unwrap();
        assert_eq!(identity.algorithm_version, version);
        assert_eq!(identity.seed.as_slice(), &[81; 32]);
        let exported = super::configuration::collect(&store, &secrets, id)
            .unwrap()
            .browser
            .unwrap();
        assert_eq!(exported.algorithm_version, version);
        assert_eq!(exported.seed.as_slice(), identity.seed.as_slice());
    }
}

#[test]
fn imports_original_uuid_fingerprint_and_independent_key_with_or_without_profile() {
    for populated in [false, true] {
        let (source, mut manifest) = fixture();
        let id = manifest.instance.id;
        let (data, mut store, secrets) = destination();
        let copy_root = tempfile::tempdir().unwrap();
        let snapshot = if populated {
            files::make_directory(&source.path().join("browser")).unwrap();
            fs::write(
                source.path().join("browser/登入資料"),
                b"original browser fixture",
            )
            .unwrap();
            let snapshot = browser_snapshot::copy(
                &source.path().join("browser"),
                &copy_root.path().join("profile"),
                &CancellationToken::new(),
            )
            .unwrap();
            fs::write(snapshot.path().join("登入資料"), b"copy rekeyed fixture").unwrap();
            manifest.browser.as_mut().unwrap().profile_present = true;
            manifest
                .entries
                .extend(snapshot.scan(&CancellationToken::new()).unwrap());
            Some(snapshot)
        } else {
            None
        };
        let stage = if let Some(snapshot) = &snapshot {
            copied_stage(source.path(), &manifest, data.path(), snapshot)
        } else {
            tests::extracted_stage(source.path(), &manifest, data.path())
        };
        let result = commit::apply(
            &mut store,
            &secrets,
            &data.path().join("instances"),
            stage,
            manifest,
        )
        .unwrap();
        assert_eq!(result.instance.id, id);
        let identity = store.browser_identity(id).unwrap();
        assert_eq!(identity.seed.as_slice(), &[81; 32]);
        assert_eq!(identity.encryption_version, 1);
        assert_eq!(imported_key(&store, &secrets, id).as_bytes(), &[93; 32]);
        if populated {
            assert_eq!(
                fs::read(source.path().join("browser/登入資料")).unwrap(),
                b"original browser fixture"
            );
            assert_eq!(
                fs::read(
                    data.path()
                        .join("instances")
                        .join(id.to_string())
                        .join("browser/登入資料")
                )
                .unwrap(),
                b"copy rekeyed fixture"
            );
        }
    }
}

#[test]
fn duplicate_uuid_or_seed_cannot_replace_an_imported_account() {
    let (source, original) = fixture();
    let id = original.instance.id;
    let (data, mut store, secrets) = destination();
    let stage = tests::extracted_stage(source.path(), &original, data.path());
    commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        original,
    )
    .unwrap();
    for same_id in [true, false] {
        let (source, mut manifest) = fixture();
        if same_id {
            manifest.instance.id = id;
        }
        let rejected_id = manifest.instance.id;
        let stage = tests::extracted_stage(source.path(), &manifest, data.path());
        assert!(
            commit::apply(
                &mut store,
                &secrets,
                &data.path().join("instances"),
                stage,
                manifest
            )
            .is_err()
        );
        assert_eq!(store.list_instances().unwrap().len(), 1);
        assert_eq!(
            store.browser_identity(id).unwrap().seed.as_slice(),
            &[81; 32]
        );
        assert_eq!(imported_key(&store, &secrets, id).as_bytes(), &[93; 32]);
        if !same_id {
            assert!(store.instance(rejected_id).unwrap().is_none());
        }
    }
}

#[test]
fn unrelated_orphaned_key_is_preserved_while_import_uses_a_new_reference() {
    let (source, manifest) = fixture();
    let id = manifest.instance.id;
    let unrelated = BrowserKeyId::generate();
    let (data, mut store, secrets) = destination();
    secrets
        .insert_browser_key(unrelated, &BrowserEncryptionKey::from_bytes([147; 32]))
        .unwrap();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    )
    .unwrap();
    let key_id = store
        .browser_identity(id)
        .unwrap()
        .encryption_key_id
        .unwrap();
    assert_ne!(key_id, unrelated);
    assert_eq!(
        secrets.browser_key(unrelated).unwrap().unwrap().as_bytes(),
        &[147; 32]
    );
    assert_eq!(
        secrets.browser_key(key_id).unwrap().unwrap().as_bytes(),
        &[93; 32]
    );
}

#[test]
fn repeated_exports_keep_fingerprint_and_issue_distinct_keys_without_changing_source_key() {
    let (source, manifest) = fixture();
    let id = manifest.instance.id;
    let (data, mut store, secrets) = destination();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    commit::apply(
        &mut store,
        &secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    )
    .unwrap();
    let first = super::configuration::collect(&store, &secrets, id)
        .unwrap()
        .browser
        .unwrap();
    let second = super::configuration::collect(&store, &secrets, id)
        .unwrap()
        .browser
        .unwrap();
    assert_eq!(first.seed.as_slice(), &[81; 32]);
    assert_eq!(second.seed.as_slice(), first.seed.as_slice());
    assert_ne!(first.key.as_bytes(), second.key.as_bytes());
    assert_ne!(first.key.as_bytes(), &[93; 32]);
    assert_ne!(second.key.as_bytes(), &[93; 32]);
    assert_eq!(imported_key(&store, &secrets, id).as_bytes(), &[93; 32]);
    assert_eq!(
        store.browser_identity(id).unwrap().seed.as_slice(),
        &[81; 32]
    );
}

fn proxy() -> ArchivedProxy {
    ArchivedProxy {
        proxy: cm_model::Proxy {
            id: ProxyId::generate(),
            name: cm_model::ProxyName::parse("Archive proxy fixture").unwrap(),
            host: cm_model::Host::parse("proxy.invalid").unwrap(),
            port: std::num::NonZeroU16::new(1080).unwrap(),
            has_credentials: true,
            protocol: cm_model::ProxyProtocol::Socks5,
            detail: None,
            created_at: jiff::Timestamp::now(),
            updated_at: jiff::Timestamp::now(),
        },
        credentials: Some(cm_model::ProxyCredentials {
            username: "fixture-user".into(),
            password: "fixture-secret".into(),
        }),
        core: None,
        hidden: false,
    }
}

#[test]
fn failed_key_creation_or_later_proxy_write_rolls_back_key_database_and_files() {
    for fail_on_key in [true, false] {
        let (source, mut manifest) = fixture();
        let id = manifest.instance.id;
        let proxy = proxy();
        manifest.instance.proxy_id = Some(proxy.proxy.id);
        manifest.proxy = Some(proxy);
        let (data, mut store, _) = destination();
        let secrets = faulty::Secrets::new(fail_on_key);
        let stage = tests::extracted_stage(source.path(), &manifest, data.path());
        assert!(
            commit::apply(
                &mut store,
                &secrets,
                &data.path().join("instances"),
                stage,
                manifest
            )
            .is_err()
        );
        assert!(store.list_instances().unwrap().is_empty());
        assert!(store.list_proxies().unwrap().is_empty());
        assert!(store.instance(id).unwrap().is_none());
        assert!(!secrets.attempted_ids().is_empty());
        for key_id in secrets.attempted_ids() {
            assert!(secrets.browser_key(key_id).unwrap().is_none());
        }
        assert_eq!(
            fs::read_dir(data.path().join("instances")).unwrap().count(),
            0
        );
        assert_eq!(
            fs::read_dir(data.path().join("account-archive-staging"))
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn competing_identical_key_is_not_deleted_after_create_only_conflict() {
    let (source, manifest) = fixture();
    let (data, mut store, _) = destination();
    let secrets = faulty::Secrets::competing();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    assert!(
        commit::apply(
            &mut store,
            &secrets,
            &data.path().join("instances"),
            stage,
            manifest
        )
        .is_err()
    );
    assert!(store.list_instances().unwrap().is_empty());
    let attempted = secrets.attempted_ids();
    assert_eq!(attempted.len(), 1);
    assert_eq!(
        secrets
            .browser_key(attempted[0])
            .unwrap()
            .unwrap()
            .as_bytes(),
        &[93; 32]
    );
    commit::recover(&store, &secrets, data.path()).unwrap();
    assert_eq!(
        secrets
            .browser_key(attempted[0])
            .unwrap()
            .unwrap()
            .as_bytes(),
        &[93; 32]
    );
}

/// Run in the desktop session; an SSH network logon has no credential store:
/// `cm_daemon-<hash>.exe --ignored --exact --test-threads=1 \
/// account_archive::browser_commit_tests::credential_manager_journal_touches_only_its_own_keys`
#[cfg(windows)]
#[test]
#[ignore = "uses only a one-time namespace in Windows Credential Manager"]
fn credential_manager_journal_touches_only_its_own_keys() {
    struct Sweep(
        cm_platform::KeychainStore,
        std::sync::Mutex<Vec<BrowserKeyId>>,
    );
    impl Sweep {
        fn own(&self) -> BrowserKeyId {
            let id = BrowserKeyId::generate();
            self.1.lock().unwrap().push(id);
            id
        }
    }
    impl Drop for Sweep {
        fn drop(&mut self) {
            for id in self.1.lock().unwrap().iter() {
                let _ = self.0.delete_browser_key(*id);
            }
        }
    }
    let namespace = format!("cm-browser-copy-test-{}", BrowserKeyId::generate());
    let sweep = Sweep(
        cm_platform::KeychainStore::new(&namespace),
        std::sync::Mutex::default(),
    );
    let secrets = &sweep.0;
    let (source, manifest) = fixture();
    let id = manifest.instance.id;
    let (data, mut store, _) = destination();
    let stage = tests::extracted_stage(source.path(), &manifest, data.path());
    let imported = commit::apply(
        &mut store,
        secrets,
        &data.path().join("instances"),
        stage,
        manifest,
    );
    let key_id = store
        .browser_identity(id)
        .unwrap()
        .encryption_key_id
        .unwrap();
    sweep.1.lock().unwrap().push(key_id);
    imported.unwrap();
    assert_eq!(imported_key(&store, secrets, id).as_bytes(), &[93; 32]);

    let owned = sweep.own();
    let key = BrowserEncryptionKey::from_bytes([53; 32]);
    secrets.insert_browser_key(owned, &key).unwrap();
    let stage = recovery::pending(data.path(), InstanceId::generate(), owned, &key, true);
    commit::recover(&store, secrets, data.path()).unwrap();
    assert!(secrets.browser_key(owned).unwrap().is_none());
    assert!(!stage.exists());

    let replaced = sweep.own();
    secrets
        .insert_browser_key(replaced, &BrowserEncryptionKey::from_bytes([179; 32]))
        .unwrap();
    let stage = recovery::pending(data.path(), InstanceId::generate(), replaced, &key, true);
    assert!(commit::recover(&store, secrets, data.path()).is_err());
    assert_eq!(
        secrets.browser_key(replaced).unwrap().unwrap().as_bytes(),
        &[179; 32]
    );
    assert!(stage.join("journal.json").exists());
    assert_eq!(imported_key(&store, secrets, id).as_bytes(), &[93; 32]);
}
