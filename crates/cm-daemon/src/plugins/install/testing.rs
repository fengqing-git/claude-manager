//! The installer's tests: an installer on a folder of its own, with stand-ins around it, and
//! signed documents made to order.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::{InstanceId, Language};
use cm_proto::{ApiError, PluginKind, PublisherTier};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::checks::Here;
pub(crate) use super::fakes::{FakeCompiler, FakeRunner, FakeSandboxes, FakeStore, Package};
use super::ports::{Compiler, Runner, Sandboxes, Store};
use super::release::Release;
use super::service::{Installer, Setup, Timing, guard};
use super::state::Record;
use crate::app_store::PackageDocument;
use crate::events::EventBus;
use crate::update::version::Version;

pub(crate) const ID: &str = "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10";
pub(crate) const SLUG: &str = "weather-helper";
pub(crate) const BAD_SIGNATURE: &str = "not-the-store";
const HASH: &str = "bc4a71180870f7945155fbb02f4b0a2e3faa2a62d6d31b7039013055ed19869a";
pub(crate) const START: i64 = 1_797_062_400;

pub(crate) fn record(id: &str, slug: &str) -> Record {
    let now = Timestamp::from_second(START).unwrap();
    Record {
        id: id.into(),
        slug: slug.into(),
        name: "Weather Helper".into(),
        names: Default::default(),
        kind: PluginKind::App,
        native: false,
        tier: PublisherTier::Partner,
        publisher: Some("Ada".into()),
        current: Release::new("1.2.0", 1).unwrap(),
        previous: None,
        pending: None,
        trial: false,
        enabled: true,
        accounts: Vec::new(),
        folders: Vec::new(),
        update: None,
        failed_update: None,
        maintenance: false,
        purged: None,
        installed_at: now,
        updated_at: now,
        dev: None,
    }
}

pub(crate) struct Harness {
    pub(crate) folder: tempfile::TempDir,
    pub(crate) store: Arc<FakeStore>,
    pub(crate) runner: Arc<FakeRunner>,
    pub(crate) compiler: Arc<FakeCompiler>,
    pub(crate) sandboxes: Arc<FakeSandboxes>,
    pub(crate) events: EventBus,
    pub(crate) clock: Arc<Mutex<Timestamp>>,
    /// The app's language, which the installer reads when it tells the app.
    pub(crate) language: Arc<Mutex<Language>>,
    pub(crate) installer: Arc<Installer>,
}

pub(crate) const TIMING: Timing = Timing {
    trial: Duration::from_millis(400),
    trial_failures: 3,
    update_every: Duration::from_secs(3600),
    longest_wait: Duration::from_secs(3600),
    wait_look: Duration::from_millis(20),
    wait_rest: Duration::from_secs(3600),
    purge_every: Duration::from_secs(3600),
    progress_every: Duration::ZERO,
};

impl Harness {
    /// An installer that has started, with nothing installed.
    pub(crate) async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let store = Arc::new(FakeStore::default());
        let clock = Arc::new(Mutex::new(Timestamp::from_second(START).unwrap()));
        let compiler = Arc::new(FakeCompiler::default());
        Self::on(
            folder,
            store,
            Arc::new(FakeRunner::default()),
            compiler,
            Arc::new(FakeSandboxes::default()),
            clock,
            Arc::new(Mutex::new(Language::En)),
            true,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn on(
        folder: tempfile::TempDir,
        store: Arc<FakeStore>,
        runner: Arc<FakeRunner>,
        compiler: Arc<FakeCompiler>,
        sandboxes: Arc<FakeSandboxes>,
        clock: Arc<Mutex<Timestamp>>,
        language: Arc<Mutex<Language>>,
        signed_in: bool,
    ) -> Self {
        let events = EventBus::new();
        let now = Arc::clone(&clock);
        let shown = Arc::clone(&language);
        let installer = Installer::new(Setup {
            data_dir: folder.path().to_owned(),
            store: Arc::clone(&store) as Arc<dyn Store>,
            runner: Arc::clone(&runner) as Arc<dyn Runner>,
            compiler: Arc::clone(&compiler) as Arc<dyn Compiler>,
            sandboxes: Arc::clone(&sandboxes) as Arc<dyn Sandboxes>,
            events: events.clone(),
            language: Box::new(move || *guard(&shown)),
            signed_in,
            here: Here {
                app: Version::parse("1.0.0").unwrap(),
                target: Some("aarch64-apple-darwin"),
            },
            timing: TIMING,
            clock: Box::new(move || *guard(&now)),
        });
        installer.recover().await.expect("recovered");
        Self {
            folder,
            store,
            runner,
            compiler,
            sandboxes,
            events,
            clock,
            language,
            installer,
        }
    }

    /// The same computer after the daemon started again: plugins stopped, memory gone.
    pub(crate) async fn restart(self) -> Self {
        self.restart_with(Arc::new(FakeRunner::default())).await
    }

    pub(crate) async fn restart_with(self, runner: Arc<FakeRunner>) -> Self {
        self.restart_as(runner, true).await
    }

    /// The same computer after the daemon started again with nobody signed in.
    pub(crate) async fn restart_signed_out(self) -> Self {
        self.restart_as(Arc::new(FakeRunner::default()), false)
            .await
    }

    async fn restart_as(self, runner: Arc<FakeRunner>, signed_in: bool) -> Self {
        let Self {
            folder,
            store,
            compiler,
            sandboxes,
            clock,
            language,
            installer,
            ..
        } = self;
        drop(installer);
        Self::on(
            folder, store, runner, compiler, sandboxes, clock, language, signed_in,
        )
        .await
    }

    pub(crate) fn plugins(&self) -> PathBuf {
        self.folder.path().join("plugins")
    }

    pub(crate) fn release(&self, folder: &str) -> PathBuf {
        self.plugins().join(ID).join(folder)
    }

    pub(crate) fn data(&self) -> PathBuf {
        self.plugins().join(ID).join("data")
    }

    pub(crate) fn pass_days(&self, days: i64) {
        let mut now = guard(&self.clock);
        *now = now
            .checked_add(SignedDuration::from_hours(24 * days))
            .unwrap();
    }

    /// Installs what the store has of [`SLUG`] now.
    pub(crate) async fn install(&self, accounts: Vec<InstanceId>) -> Result<(), ApiError> {
        let package = self.store.package(SLUG, None).await?;
        self.installer
            .install(SLUG, &package.document.package.sha256, accounts)
            .await
    }

    /// What is under `folder`, relative, sorted.
    pub(crate) fn tree(folder: &Path) -> Vec<String> {
        let mut found = Vec::new();
        let mut stack = vec![folder.to_path_buf()];
        while let Some(at) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&at) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = path
                    .strip_prefix(folder)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                if entry.file_type().unwrap().is_dir() {
                    stack.push(path);
                    found.push(format!("{name}/"));
                } else {
                    found.push(name);
                }
            }
        }
        found.sort();
        found
    }
}

/// Waits for `done`, up to 20 seconds for a busy computer.
pub(crate) async fn eventually(mut done: impl FnMut() -> bool) {
    for _ in 0..2000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(done(), "it did not happen in time");
}

/// A document as the store signs it, changed by `edit`.
pub(crate) fn document_with(edit: impl FnOnce(&mut Value)) -> PackageDocument {
    let mut value = json!({
        "v": 1,
        "typ": "storePackage",
        "plugin": ID,
        "slug": "weather-helper",
        "version": "1.2.0",
        "build": 1,
        "kind": "app",
        "native": false,
        "targets": ["wasm32-wasip3"],
        "developer": {"id": "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f", "tier": "partner"},
        "permissions": ["accounts.read", "chat.send"],
        "network": ["api.open-meteo.com"],
        "package": {"sha256": HASH, "size": 48213},
        "files": [{"path": "cm-plugin.json", "size": 2, "sha256": HASH}],
        "review": null,
        "minApp": "0.1.0",
        "issuedAt": "2026-12-12T08:00:00Z"
    });
    edit(&mut value);
    serde_json::from_value(value).expect("a document")
}

pub(crate) fn tier(document: &mut Value, tier: &str) {
    document["developer"]["tier"] = json!(tier);
}
