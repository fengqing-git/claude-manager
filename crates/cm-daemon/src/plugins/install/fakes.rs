//! Stand-ins for the store, the place plugins run, the compiler and the sandbox, and packages
//! made to order, for the installer's tests.

use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use cm_proto::{
    ApiError, ErrorCode, PluginBlock, PluginBlockAction, PluginGrantEnd, PluginLogLevel,
    PluginLogLine,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, watch};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::ports::{Compiler, Launch, RunState, RunStatus, Runner, Sandboxes, Store};
use super::service::guard;
use super::testing::{BAD_SIGNATURE, ID, SLUG, START};
use super::unpack::hex;
use crate::app_store::{PackageDocument, StorePackage};
use crate::auth::signed::Signed;

/// A package: its zip and its signed document, both changeable before [`Package::seal`].
#[derive(Debug, Clone)]
pub(crate) struct Package {
    pub(crate) files: Vec<(String, Vec<u8>)>,
    pub(crate) manifest: Value,
    pub(crate) document: Value,
    /// Entries in the zip the document does not list.
    pub(crate) extra: Vec<(String, Vec<u8>)>,
    /// Symbolic links in the zip, by name and target.
    pub(crate) links: Vec<(String, String)>,
}

impl Package {
    pub(crate) fn new(version: &str, build: u32) -> Self {
        let manifest = json!({
            "schema": 1, "name": "Weather Helper", "slug": SLUG, "version": version,
            "kind": "app", "language": "rust", "api": "1",
            "summary": {"zh-TW": "天氣", "zh-CN": "天气", "en": "Weather", "ja": "天気"},
            "icon": "assets/icon.png", "categories": ["productivity"],
            "build": {"rust": {"package": "weather_helper"}},
            "permissions": [{"scope": "chat.send", "why": {"en": "To post forecasts"}}],
            "network": {"domains": [{"host": "api.open-meteo.com"}]},
            "ui": {"placements": [{"id": "main", "where": "sidebar", "entry": "ui/index.html", "title": {"en": "Weather"}}]},
            "minApp": "0.1.0"
        });
        let document = json!({
            "v": 1, "typ": "storePackage", "plugin": ID, "slug": SLUG, "version": version,
            "build": build, "kind": "app", "native": false, "targets": ["wasm32-wasip3"],
            "developer": {"id": "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f", "tier": "partner"},
            "permissions": ["chat.send"], "network": ["api.open-meteo.com"],
            "review": null, "minApp": "0.1.0", "issuedAt": "2026-12-12T08:00:00Z"
        });
        Self {
            files: vec![
                ("assets/icon.png".into(), b"\x89PNG icon".to_vec()),
                (
                    "plugin.wasm".into(),
                    format!("component {version}+{build}").into_bytes(),
                ),
                ("ui/app.js".into(), b"console.log('hi')".to_vec()),
                (
                    "ui/index.html".into(),
                    b"<!doctype html><p>Weather</p>".to_vec(),
                ),
            ],
            manifest,
            document,
            extra: Vec::new(),
            links: Vec::new(),
        }
    }

    pub(crate) fn account_level(mut self) -> Self {
        self.manifest["kind"] = json!("account");
        self.document["kind"] = json!("account");
        self
    }

    /// The zip and the signed document listing exactly what is in it (`listed` may differ).
    pub(crate) fn seal(&self) -> Sealed {
        let mut files = self.files.clone();
        files.push((
            "cm-plugin.json".into(),
            self.manifest.to_string().into_bytes(),
        ));
        files.sort();
        let mut entries = files.clone();
        entries.extend(self.extra.iter().cloned());
        let zip = zip_with_links(&entries, &self.links);
        let mut document = self.document.clone();
        if document.get("files").is_none() {
            document["files"] = files
                .iter()
                .map(|(path, bytes)| json!({"path": path, "size": bytes.len(), "sha256": hex(&Sha256::digest(bytes))}))
                .collect();
        }
        if document.get("package").is_none() {
            document["package"] = json!({"sha256": hex(&Sha256::digest(&zip)), "size": zip.len()});
        }
        let parsed: PackageDocument = serde_json::from_value(document.clone()).expect("a document");
        Sealed {
            zip,
            package: StorePackage {
                envelope: Signed {
                    payload: document.to_string(),
                    signature: "store".into(),
                    key_id: "store-1".into(),
                },
                document: parsed,
            },
        }
    }
}

fn zip_with_links(files: &[(String, Vec<u8>)], links: &[(String, String)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in files {
        zip.start_file(path.as_str(), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    for (path, target) in links {
        zip.add_symlink(path.as_str(), target.as_str(), SimpleFileOptions::default())
            .unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[derive(Debug, Clone)]
pub(crate) struct Sealed {
    pub(crate) zip: Vec<u8>,
    pub(crate) package: StorePackage,
}

#[derive(Default)]
pub(crate) struct FakeStore {
    pub(crate) current: Mutex<HashMap<String, Sealed>>,
    pub(crate) maintenance: Mutex<HashSet<String>>,
    pub(crate) blocks: Mutex<HashMap<String, (Option<String>, PluginBlock)>>,
    /// By slug, as plugins loaded from folders are looked up.
    pub(crate) slug_blocks: Mutex<HashMap<String, (Option<String>, PluginBlock)>>,
    pub(crate) blocklist: watch::Sender<u64>,
    pub(crate) installed: Mutex<Vec<(String, String)>>,
    pub(crate) removed: Mutex<Vec<String>>,
    /// Downloads wait for this when set, to test stopping half way.
    pub(crate) hold: Mutex<Option<Arc<Notify>>>,
    /// The zip handed out in place of the signed one, as a broken download would.
    pub(crate) swapped: Mutex<Option<Vec<u8>>>,
    /// What the server answers every request, as when nobody is signed in, the person is
    /// banned or the store is closed. The blocklist kept here still answers.
    pub(crate) refusing: Mutex<Option<ErrorCode>>,
    /// The store opens once this is told when set, and else is open.
    pub(crate) opening: Mutex<Option<Arc<Notify>>>,
    /// How many packages it was asked for.
    pub(crate) asked: Mutex<usize>,
}

impl FakeStore {
    pub(crate) fn publish(&self, package: &Package) -> Sealed {
        let sealed = package.seal();
        guard(&self.current).insert(sealed.package.document.slug.clone(), sealed.clone());
        sealed
    }

    /// The package of [`SLUG`] the store has now.
    pub(crate) fn package_now(&self) -> StorePackage {
        guard(&self.current)
            .get(SLUG)
            .expect("published")
            .package
            .clone()
    }

    pub(crate) fn block(&self, version: Option<&str>, action: PluginBlockAction) {
        let block = PluginBlock {
            action,
            reason: "found to be unsafe".into(),
        };
        guard(&self.blocks).insert(ID.into(), (version.map(str::to_owned), block));
        self.blocklist.send_modify(|serial| *serial += 1);
    }

    /// Blocks the store's plugin `slug` as the list names it with its id.
    pub(crate) fn block_slug(&self, slug: &str, version: Option<&str>, action: PluginBlockAction) {
        let block = PluginBlock {
            action,
            reason: "found to be unsafe".into(),
        };
        guard(&self.slug_blocks).insert(slug.into(), (version.map(str::to_owned), block));
        self.blocklist.send_modify(|serial| *serial += 1);
    }

    pub(crate) fn unblock(&self) {
        guard(&self.blocks).clear();
        guard(&self.slug_blocks).clear();
        self.blocklist.send_modify(|serial| *serial += 1);
    }
}

#[async_trait]
impl Store for FakeStore {
    async fn opened(&self) {
        let opening = guard(&self.opening).clone();
        if let Some(opening) = opening {
            opening.notified().await;
        }
    }

    async fn package(&self, slug: &str, _version: Option<&str>) -> Result<StorePackage, ApiError> {
        *guard(&self.asked) += 1;
        if let Some(code) = *guard(&self.refusing) {
            return Err(ApiError::new(code, "refused"));
        }
        if guard(&self.maintenance).contains(slug) {
            return Err(ApiError::new(ErrorCode::PluginMaintenance, "maintenance"));
        }
        guard(&self.current)
            .get(slug)
            .map(|sealed| sealed.package.clone())
            .ok_or_else(|| ApiError::not_found("plugin", slug))
    }

    async fn download(
        &self,
        package: &StorePackage,
        folder: &Path,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<PathBuf, ApiError> {
        if let Some(code) = *guard(&self.refusing) {
            return Err(ApiError::new(code, "refused"));
        }
        let hold = guard(&self.hold).clone();
        if let Some(hold) = hold {
            std::fs::write(folder.join("part"), b"half").unwrap();
            hold.notified().await;
        }
        let zip = guard(&self.swapped).clone().or_else(|| {
            guard(&self.current)
                .values()
                .find(|sealed| sealed.package.document.package == package.document.package)
                .map(|sealed| sealed.zip.clone())
        });
        let zip = zip.ok_or_else(|| ApiError::not_found("version", "zip"))?;
        let total = u64::try_from(zip.len()).unwrap();
        progress(total / 2, total);
        progress(total, total);
        let path = folder.join("package.zip");
        std::fs::write(&path, zip).unwrap();
        Ok(path)
    }

    fn verify(&self, envelope: &Signed) -> Result<PackageDocument, ApiError> {
        if envelope.signature == BAD_SIGNATURE {
            return Err(ApiError::new(ErrorCode::PluginPackageInvalid, "signature"));
        }
        serde_json::from_str(&envelope.payload)
            .map_err(|_| ApiError::new(ErrorCode::PluginPackageInvalid, "document"))
    }

    fn blocked(&self, plugin: &str, version: &str) -> Option<PluginBlock> {
        let blocks = guard(&self.blocks);
        let (versions, block) = blocks.get(plugin)?;
        versions
            .as_deref()
            .is_none_or(|blocked| blocked == version)
            .then(|| block.clone())
    }

    fn blocked_slug(&self, slug: &str, version: &str) -> Option<PluginBlock> {
        let blocks = guard(&self.slug_blocks);
        let (versions, block) = blocks.get(slug)?;
        versions
            .as_deref()
            .is_none_or(|blocked| blocked == version)
            .then(|| block.clone())
    }

    fn blocklist_changes(&self) -> watch::Receiver<u64> {
        self.blocklist.subscribe()
    }

    fn report_installed(&self, slug: &str, version: &str) {
        guard(&self.installed).push((slug.into(), version.into()));
    }

    fn report_removed(&self, slug: &str) {
        guard(&self.removed).push(slug.into());
    }
}

#[derive(Default)]
pub(crate) struct FakeRunner {
    pub(crate) starts: Mutex<Vec<Launch>>,
    pub(crate) statuses: Mutex<HashMap<String, watch::Sender<RunStatus>>>,
    /// Versions that fail to start.
    pub(crate) broken: Mutex<HashSet<String>>,
    /// Versions that start, then keep ending by themselves.
    pub(crate) crashing: Mutex<HashSet<String>>,
    /// Starts wait for this when set, to test what happens meanwhile.
    pub(crate) hold: Mutex<Option<Arc<Notify>>>,
    /// Why plugins were stopped, in order; `None` for everyone's sessions ending at once.
    pub(crate) stops: Mutex<Vec<Option<PluginGrantEnd>>>,
    /// The plugins that host a session now, which ends when they stop.
    pub(crate) sessions: Mutex<HashSet<String>>,
    /// The plugins whose session ends right after someone looked at it.
    pub(crate) ending: Mutex<HashSet<String>>,
    pub(crate) session_changes: watch::Sender<u64>,
    /// The plugins with a conversation at work now, which ends when they stop.
    pub(crate) busy: Mutex<HashSet<String>>,
}

impl FakeRunner {
    fn set(&self, id: &str, state: RunState, failures: u32) {
        let status = RunStatus { state, failures };
        guard(&self.statuses)
            .entry(id.to_owned())
            .or_insert_with(|| watch::Sender::new(status.clone()))
            .send_replace(status);
    }

    /// `id` opens a session, or its session ends.
    pub(crate) fn set_session(&self, id: &str, is_open: bool) {
        let mut sessions = guard(&self.sessions);
        let changed = if is_open {
            sessions.insert(id.to_owned())
        } else {
            sessions.remove(id)
        };
        drop(sessions);
        if changed {
            self.session_changes.send_modify(|count| *count += 1);
        }
    }

    /// A conversation `id` opened begins to answer, or has answered.
    pub(crate) fn set_busy(&self, id: &str, is_busy: bool) {
        let mut busy = guard(&self.busy);
        if is_busy {
            busy.insert(id.to_owned());
        } else {
            busy.remove(id);
        }
    }

    pub(crate) fn last_start(&self) -> Option<Launch> {
        guard(&self.starts).last().cloned()
    }

    pub(crate) fn state(&self, id: &str) -> Option<RunState> {
        self.status(id).map(|status| status.state)
    }
}

#[async_trait]
impl Runner for FakeRunner {
    async fn start(&self, launch: Launch) -> Result<(), String> {
        let (id, version) = (launch.id.clone(), launch.version.clone());
        // What ran before stops first.
        self.set_session(&id, false);
        self.set_busy(&id, false);
        guard(&self.starts).push(launch);
        let hold = guard(&self.hold).clone();
        if let Some(hold) = hold {
            hold.notified().await;
        }
        if guard(&self.broken).contains(&version) {
            self.set(&id, RunState::Waiting, 1);
            return Err("lifecycle.start failed".into());
        }
        self.set(&id, RunState::Running, 0);
        if guard(&self.crashing).contains(&version) {
            self.set(&id, RunState::Waiting, 3);
        }
        Ok(())
    }

    async fn stop(&self, id: &str, why: PluginGrantEnd) {
        guard(&self.stops).push(Some(why));
        self.set_session(id, false);
        self.set_busy(id, false);
        if guard(&self.statuses).contains_key(id) {
            self.set(id, RunState::Stopped, 0);
        }
    }

    fn sign_out(&self) {
        guard(&self.stops).push(None);
        let ended = !std::mem::take(&mut *guard(&self.sessions)).is_empty();
        if ended {
            self.session_changes.send_modify(|count| *count += 1);
        }
    }

    fn status(&self, id: &str) -> Option<RunStatus> {
        guard(&self.statuses)
            .get(id)
            .map(|status| status.borrow().clone())
    }

    fn watch(&self, id: &str) -> Option<watch::Receiver<RunStatus>> {
        guard(&self.statuses).get(id).map(watch::Sender::subscribe)
    }

    fn hosts_session(&self, id: &str) -> bool {
        let is_open = guard(&self.sessions).contains(id);
        if guard(&self.ending).remove(id) {
            self.set_session(id, false);
        }
        is_open
    }

    fn session_changes(&self) -> watch::Receiver<u64> {
        self.session_changes.subscribe()
    }

    fn has_busy_conversation(&self, id: &str) -> bool {
        guard(&self.busy).contains(id)
    }

    fn log(&self, _id: &str, lines: usize) -> Vec<PluginLogLine> {
        let line = PluginLogLine {
            at: Timestamp::from_second(START).unwrap(),
            level: PluginLogLevel::Info,
            message: "hello from the plugin".into(),
        };
        vec![line; lines.min(1)]
    }
}

#[derive(Default)]
pub(crate) struct FakeCompiler {
    pub(crate) fails: Mutex<bool>,
}

#[async_trait]
impl Compiler for FakeCompiler {
    async fn precompile(&self, wasm: &Path, out: &Path) -> Result<(), String> {
        if *guard(&self.fails) {
            return Err("not a component".into());
        }
        let component = std::fs::read(wasm).map_err(|error| error.to_string())?;
        std::fs::write(out, [b"compiled ".as_slice(), &component].concat())
            .map_err(|error| error.to_string())
    }
}

/// The slugs whose sandboxes were deleted, in order.
#[derive(Default)]
pub(crate) struct FakeSandboxes {
    pub(crate) deleted: Mutex<Vec<String>>,
}

#[async_trait]
impl Sandboxes for FakeSandboxes {
    async fn delete(&self, slug: &str) -> Result<(), String> {
        guard(&self.deleted).push(slug.to_owned());
        Ok(())
    }
}
