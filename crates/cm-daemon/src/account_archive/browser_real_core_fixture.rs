//! The accounts, exports and imports behind `browser_real_core_tests.rs`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_model::{Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_platform::{KeychainStore, SecretStore};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::super::format::Manifest;
use super::super::{
    browser_export, browser_import, browser_snapshot, codec, commit, configuration, files, tests,
    workspace,
};
use crate::browser::rekey::ProfileCopy;
use crate::browser::rekey::real_core::{Account, RealCore, logged_diagnostics};
use crate::browser::rekey::real_core_site::{Report, Site};

/// One independent environment, as a second computer would have.
pub(super) struct Computer {
    data: tempfile::TempDir,
    pub store: Store,
    pub secrets: Arc<KeychainStore>,
}

impl Computer {
    pub fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        cm_platform::create_private_dir(&data.path().join("instances")).unwrap();
        let store = Store::open(&data.path().join("state.db")).unwrap();
        let namespace = format!(
            "cm-browser-copy-test-{}",
            cm_model::BrowserKeyId::generate()
        );
        Self {
            data,
            store,
            secrets: Arc::new(KeychainStore::new(namespace)),
        }
    }

    fn instances(&self) -> PathBuf {
        self.data.path().join("instances")
    }

    pub fn profile(&self, id: InstanceId) -> PathBuf {
        self.instances().join(id.to_string()).join("browser")
    }

    fn create_account(&mut self, name: &str) -> Instance {
        let instance = self
            .store
            .create_instance(NewInstanceRecord {
                id: InstanceId::generate(),
                name: InstanceName::parse(name).unwrap(),
                color: None,
                proxy_id: None,
                environment: Environment {
                    timezone: Timezone::utc(),
                    locale: Locale::parse("en_US.UTF-8").unwrap(),
                },
                resources: Resources::DEFAULT,
                hardware: cm_model::HardwareProfile::default(),
                share_sessions: false,
                sync_host_sessions: false,
                claude_version: None,
                created_at: Timestamp::now(),
            })
            .unwrap();
        let root = self.instances().join(instance.id.to_string());
        cm_platform::create_private_dir(&root).unwrap();
        fs::write(root.join("instance.json"), b"{\"format\":1}").unwrap();
        instance
    }

    pub fn unfinished_conversions(&self) -> usize {
        fs::read_dir(self.data.path().join("bc")).unwrap().count()
    }

    pub fn account<'a>(&self, instance: &'a Instance, profile: &'a Path) -> Account<'a> {
        let identity = self.store.browser_identity(instance.id).unwrap();
        let key = identity
            .encryption_key_id
            .map(|id| self.secrets.browser_key(id).unwrap().unwrap());
        Account {
            instance,
            profile,
            identity,
            key,
        }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        for instance in self.store.list_instances().unwrap_or_default() {
            if let Ok(identity) = self.store.browser_identity(instance.id)
                && let Some(id) = identity.encryption_key_id
            {
                let _ = self.secrets.delete_browser_key(id);
            }
        }
    }
}

/// What the App's export does after stopping the account, up to the finished encrypted file.
pub(super) async fn export(computer: &Computer, id: InstanceId, archive: &Path) {
    let token = CancellationToken::new();
    let mut manifest: Manifest =
        configuration::collect(&computer.store, computer.secrets.as_ref(), id).unwrap();
    let root = computer.instances().join(id.to_string());
    let folder = workspace::conversion_folder(computer.data.path()).unwrap();
    let snapshot = browser_export::copy_profile(
        Arc::clone(&computer.secrets) as Arc<dyn SecretStore>,
        computer.store.browser_identity(id).unwrap(),
        &mut manifest,
        &root,
        Some(folder.path()),
        &token,
    )
    .await
    .unwrap_or_else(|error| panic!("{error:?}\n{}", logged_diagnostics()))
    .expect("the account has a browser profile")
    .0
    .removing(folder);
    manifest.entries = files::scan(&root, &token).unwrap();
    manifest.entries.extend(snapshot.scan(&token).unwrap());
    manifest.entries.sort_by(|a, b| a.path.cmp(&b.path));
    codec::write_with_browser(
        &root,
        archive,
        &manifest,
        &tests::password(),
        false,
        4,
        &token,
        Some(&snapshot),
        &crate::account_archive::progress::Progress::silent(),
    )
    .unwrap();
}

/// What the App's import does, ending with the new account in this computer's database.
pub(super) async fn import(computer: &mut Computer, archive: &Path) -> Instance {
    let token = CancellationToken::new();
    let staging = computer.data.path().join("account-archive-staging");
    files::make_directory(&staging).unwrap();
    let stage = tempfile::Builder::new()
        .prefix("import-")
        .tempdir_in(&staging)
        .unwrap();
    files::make_directory(&stage.path().join("account")).unwrap();
    let mut manifest = codec::read(
        archive,
        &tests::password(),
        Some(&stage.path().join("account")),
        &token,
    )
    .unwrap();
    let conversions = workspace::conversion_folder(computer.data.path()).unwrap();
    browser_import::prepare(&mut manifest, stage.path(), conversions.path(), &token)
        .await
        .unwrap_or_else(|error| panic!("{error:?}\n{}", logged_diagnostics()));
    let instances = computer.instances();
    commit::apply(
        &mut computer.store,
        computer.secrets.as_ref(),
        &instances,
        stage,
        manifest,
    )
    .unwrap()
    .instance
}

/// Every persistent file of a closed profile, ignoring what a run or test harness adds.
pub(super) fn profile_digest(root: &Path) -> String {
    fn visit(path: &Path, relative: &str, digest: &mut Sha256) {
        let mut entries: Vec<_> = fs::read_dir(path)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        for name in entries {
            let text = name.to_str().unwrap();
            let child = format!("{relative}/{text}");
            if !browser_snapshot::paths::persistent(&child)
                || child == "browser/cm-diagnostic-stderr.log"
            {
                continue;
            }
            digest.update(child.as_bytes());
            let target = path.join(&name);
            if target.is_dir() {
                visit(&target, &child, digest);
            } else {
                digest.update(fs::read(target).unwrap());
            }
        }
    }
    let mut digest = Sha256::new();
    visit(root, "browser", &mut digest);
    files::hex(&digest.finalize())
}

/// The stored login cookie, read straight from the closed profile's database.
fn stored_cookie(profile: &Path) -> Vec<u8> {
    let cookies = rusqlite::Connection::open_with_flags(
        profile.join("Default").join("Network").join("Cookies"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    cookies
        .query_row(
            "SELECT encrypted_value FROM cookies WHERE name = 'cm_login'",
            [],
            |row| row.get(0),
        )
        .unwrap()
}

/// Seeds a real legacy account: DPAPI-wrapped key in Local State, ciphertext in `v10` format.
pub(super) async fn seeded_source(
    core: &RealCore,
    site: &Site,
    computer: &mut Computer,
) -> (Instance, Report) {
    let source = computer.create_account("CM Copy Source");
    let profile = computer.profile(source.id);
    assert_eq!(
        computer
            .store
            .browser_identity(source.id)
            .unwrap()
            .encryption_version,
        0,
        "new Windows accounts start as legacy profiles"
    );
    let seeded = core
        .visit(computer.account(&source, &profile), site, &site.seed_url())
        .await;
    assert_eq!(seeded.storage, site.nonce());
    assert_eq!(seeded.indexed, site.nonce());
    assert_eq!(
        seeded.cookies,
        [
            format!("cm_login={}", site.nonce()),
            format!("cm_session={}", site.nonce())
        ]
    );
    assert!(!seeded.canvas.is_empty());
    let cookie = stored_cookie(&profile);
    assert!(cookie.starts_with(b"v10"), "a legacy core writes v10");
    assert!(!contains(&cookie, site.nonce().as_bytes()));
    (source, seeded)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|part| part == needle)
}

pub(super) fn assert_converted(profile: &Path, nonce: &str) {
    assert!(profile.join("CM Profile Key").is_file());
    let cookie = stored_cookie(profile);
    assert!(cookie.starts_with(b"cm1"), "the copy uses its own key");
    assert!(!contains(&cookie, nonce.as_bytes()));
}

pub(super) async fn snapshot_of(
    computer: &Computer,
    source: &Instance,
    workspace: &Path,
) -> browser_snapshot::Snapshot {
    let parent = workspace.join(source.id.to_string());
    cm_platform::create_private_dir(&parent).unwrap();
    browser_snapshot::copy(
        &computer.profile(source.id),
        &parent.join("browser"),
        &CancellationToken::new(),
    )
    .unwrap()
}

pub(super) fn copy_of(computer: &Computer, source: &Instance, profile: &Path) -> ProfileCopy {
    ProfileCopy {
        instance: source.clone(),
        target: source.id,
        profile: profile.to_owned(),
        identity: computer.store.browser_identity(source.id).unwrap(),
        source_key: None,
        target_key: cm_platform::BrowserEncryptionKey::from_bytes([211; 32]),
    }
}

/// A file a live process holds open cannot be removed, so this proves nothing kept running.
pub(super) async fn removable(path: &Path) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        match fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(error) if tokio::time::Instant::now() >= deadline => {
                panic!("the profile copy stayed in use: {error}");
            }
            Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
        }
    }
}
