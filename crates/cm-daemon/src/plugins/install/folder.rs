//! Plugins loaded from folders in developer mode (`docs/plugins.md`〈在自己電腦上開發〉). The
//! package `cm-plugin` made is checked, unpacked, compiled and run as a store plugin's is; only the
//! store's signed document is replaced by one the app writes, which no store plugin's release is
//! ever read with. They have ids and slugs of their own, run only while developer mode is on, and
//! have no updates, install reports or seven days to restore them.

use std::path::PathBuf;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_plugin_channel::RESERVED_PERMISSIONS;
use cm_proto::{ApiError, ErrorCode, PluginGrantEnd, PluginKind, PluginLogLevel, PublisherTier};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::adding::{attachable, blocked};
use super::checks;
use super::loaded::Loaded;
use super::names::folder_slug;
use super::prepare::Source;
use super::service::{Installer, cancelled, not_installed, start_failed};
use super::state::{FromFolder, Record};
use crate::app_store::PackageDocument;

/// What the document kept beside a release loaded from a folder says it is.
const SOURCE: &str = "folder";

/// A package `cm-plugin` made from a folder, with the document the app wrote for it.
#[derive(Debug, Clone)]
pub(crate) struct FolderPackage {
    pub(crate) zip: PathBuf,
    pub(crate) document: PackageDocument,
    /// What it runs as: [`folder_slug`] of its manifest's slug.
    pub(crate) slug: String,
}

/// Where a package loaded from a folder comes from, and who it is from.
#[derive(Debug, Clone)]
pub(crate) struct FolderOrigin {
    pub(crate) folder: PathBuf,
    /// The developer's name at the store, shown as the publisher.
    pub(crate) publisher: Option<String>,
}

/// A plugin loaded from a folder, as developer mode lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderPlugin {
    pub(crate) id: String,
    /// As its manifest says.
    pub(crate) slug: String,
    pub(crate) name: String,
    pub(crate) folder: PathBuf,
    pub(crate) auto_reload: bool,
    pub(crate) version: String,
    pub(crate) build: u32,
    pub(crate) kind: PluginKind,
    pub(crate) tier: PublisherTier,
    pub(crate) loaded_at: Timestamp,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderEnvelope {
    source: String,
    document: PackageDocument,
}

/// The document kept beside a release loaded from a folder.
pub(super) fn folder_envelope(document: &PackageDocument) -> serde_json::Result<Vec<u8>> {
    serde_json::to_vec(&FolderEnvelope {
        source: SOURCE.to_owned(),
        document: document.clone(),
    })
}

/// Nobody signed it, so another program could have changed it: one that says of its plugin what
/// the app writes of none that came from a folder (`dev/document.rs`) is damaged.
pub(super) fn read_folder_envelope(bytes: &[u8]) -> Option<PackageDocument> {
    let envelope: FolderEnvelope = serde_json::from_slice(bytes).ok()?;
    let document = envelope.document;
    let is_reserved = |scope: &String| RESERVED_PERMISSIONS.contains(&scope.as_str());
    let claims_more = document.native
        || document.developer.tier == PublisherTier::Official
        || document.permissions.iter().any(is_reserved);
    (envelope.source == SOURCE && !claims_more).then_some(document)
}

/// The id of the plugin `slug` loaded from a folder: the same for every folder with that slug,
/// so its data is there again when it is loaded again, and never a store plugin's, which are
/// UUIDs of other versions.
pub(crate) fn folder_plugin_id(slug: &str) -> String {
    let hash = Sha256::digest(format!("cm-dev-plugin:{slug}").as_bytes());
    let mut bytes = [0_u8; 16];
    bytes.copy_from_slice(&hash[..16]);
    // Version 8 (custom), variant RFC 9562.
    bytes[6] = (bytes[6] & 0x0f) | 0x80;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(bytes).hyphenated().to_string()
}

pub(crate) fn developer_mode_off() -> ApiError {
    ApiError::new(
        ErrorCode::DeveloperModeOff,
        "plugins loaded from folders run only while developer mode is on",
    )
}

impl Installer {
    /// Lets plugins loaded from folders run, and starts those that are on. Nothing is let run
    /// while nobody is signed in: a sign-out closes the way again (`members.rs`).
    pub(crate) async fn allow_folders(&self) {
        self.wait_ready().await;
        self.set_folders_allowed(true);
        if !self.may_run() {
            self.set_folders_allowed(false);
            return;
        }
        for id in self.folder_ids() {
            let Some(record) = self.read(|state| state.record(&id).cloned()) else {
                continue;
            };
            let _lock = self.lock(&record.slug).await;
            if self.loaded(&id).is_none() {
                match self.load(&record, record.current).await {
                    Ok(loaded) => self.set_loaded(&id, Some(loaded)),
                    Err(trouble) => {
                        self.note(
                            &id,
                            PluginLogLevel::Error,
                            format!("{} can't start: {trouble}", record.current),
                        );
                        self.set_trouble(&id, Some(trouble));
                        continue;
                    }
                }
            }
            if let Some(record) = self.read(|state| state.record(&id).cloned()) {
                self.start_if_stopped(&record).await;
            }
        }
        self.changed();
    }

    /// Stops every plugin loaded from a folder, and keeps them stopped; their data stays.
    pub(crate) async fn stop_folders(&self) {
        self.set_folders_allowed(false);
        for id in self.folder_ids() {
            let Some(slug) = self.read(|state| state.record(&id).map(|record| record.slug.clone()))
            else {
                continue;
            };
            self.cancel(&slug);
            let _lock = self.lock(&slug).await;
            let why = PluginGrantEnd::PluginDisabled;
            self.runner.stop(&id, why).await;
        }
        self.changed();
    }

    fn folder_ids(&self) -> Vec<String> {
        self.read(|state| {
            state
                .plugins
                .iter()
                .filter(|record| record.dev.is_some())
                .map(|record| record.id.clone())
                .collect()
        })
    }

    /// The plugins loaded from folders, in the order they were first loaded, named in the
    /// app's language.
    pub(crate) fn folder_plugins(&self) -> Vec<FolderPlugin> {
        let language = self.language();
        let records: Vec<Record> = self.read(|state| {
            state
                .plugins
                .iter()
                .filter(|record| record.dev.is_some())
                .cloned()
                .collect()
        });
        records
            .iter()
            .filter_map(|record| {
                let dev = record.dev.as_ref()?;
                let name = self.loaded(&record.id).map_or_else(
                    || record.name_in(language),
                    |loaded| loaded.manifest.name_in(language),
                );
                Some(FolderPlugin {
                    id: record.id.clone(),
                    slug: dev.slug.clone(),
                    name,
                    folder: dev.folder.clone(),
                    auto_reload: dev.auto_reload,
                    version: record.current.version.to_string(),
                    build: record.current.build,
                    kind: record.kind,
                    tier: record.tier,
                    loaded_at: record.updated_at,
                })
            })
            .collect()
    }

    /// The release that runs, or would, of the plugin `id`, read and checked.
    pub(crate) fn running(&self, id: &str) -> Option<Arc<Loaded>> {
        self.loaded(id)
    }

    /// Checks the document written for a package from a folder as a store plugin's is checked:
    /// for this app and computer, with permissions this app knows, no larger than its
    /// developer may send.
    pub(crate) fn check_folder(&self, document: &PackageDocument) -> Result<(), ApiError> {
        checks::check(document, &document.slug, None, self.here).map(|_| ())
    }

    /// What the store's blocklist says of `version` of a plugin with the slug `slug`.
    pub(crate) fn folder_block(&self, slug: &str, version: &str) -> Option<cm_proto::PluginBlock> {
        self.store.blocked_slug(slug, version)
    }

    /// Whether `id` is installed, from the store or a folder.
    pub(crate) fn is_installed(&self, id: &str) -> bool {
        self.read(|state| state.record(id).is_some())
    }

    /// The number of the next build of the plugin `slug` loaded from a folder, kept so no two
    /// builds of it share a release's folder: 1 for one not loaded yet.
    pub(crate) async fn next_folder_build(&self, slug: &str) -> Result<u32, ApiError> {
        let id = folder_plugin_id(slug);
        if !self.is_installed(&id) {
            return Ok(1);
        }
        let next = self
            .change(|state| {
                let dev = state.record_mut(&id)?.dev.as_mut()?;
                dev.builds = dev.builds.saturating_add(1);
                Some(dev.builds)
            })
            .await?;
        next.ok_or_else(|| not_installed(&id))
    }

    /// Turns building `id` again on every change in its folder on or off.
    pub(crate) async fn set_auto_reload(&self, id: &str, enabled: bool) -> Result<(), ApiError> {
        let changed = self
            .change(|state| {
                let dev = state.record_mut(id)?.dev.as_mut()?;
                dev.auto_reload = enabled;
                Some(())
            })
            .await?;
        changed.ok_or_else(|| not_installed(id))?;
        self.changed();
        Ok(())
    }

    /// Installs `package`, made from `origin`'s folder, and starts it while developer mode is
    /// on: as a new plugin attached to `accounts`, or as a new build of the one loaded before
    /// with its slug, from this folder or another, which it then comes from. A new build that
    /// does not start gives way to the one that ran. [`Installer::cancel`] with its `slug`
    /// stops it.
    pub(crate) async fn install_folder(
        &self,
        package: &FolderPackage,
        origin: &FolderOrigin,
        accounts: Vec<InstanceId>,
    ) -> Result<(), ApiError> {
        if !self.folders_allowed() {
            return Err(developer_mode_off());
        }
        let document = &package.document;
        if package.slug != folder_slug(&document.slug)
            || document.plugin != folder_plugin_id(&document.slug)
        {
            return Err(ApiError::internal(
                "a package from a folder is named as another plugin",
            ));
        }
        let work = self.begin(&package.slug)?;
        let _lock = self.lock(&package.slug).await;
        let release = checks::check(document, &document.slug, None, self.here)?;
        if let Some(block) = self.store.blocked_slug(&document.slug, &document.version) {
            return Err(blocked(&block.reason));
        }
        let existing = self.read(|state| state.record(&document.plugin).cloned());
        let result = match existing {
            None => {
                self.add_folder(package, origin, accounts, release, &work)
                    .await
            }
            Some(record) => {
                if record.dev.is_none() || record.kind != document.kind {
                    return Err(ApiError::invalid_request(
                        "the plugin changed between app and account level; remove it and load its folder again",
                    )
                    .with_param("field", "kind"));
                }
                if self.layout.release(&record.id, release).exists() {
                    return Err(ApiError::new(
                        ErrorCode::Conflict,
                        "this build of the plugin is installed already",
                    ));
                }
                let loaded = match self
                    .prepare(Source::Folder(package), release, &work.cancel)
                    .await
                {
                    Ok(loaded) => loaded,
                    Err(error) => {
                        self.throw_away(&record.id, release, true).await;
                        return Err(error);
                    }
                };
                let switched = self.switch(record.clone(), loaded, &work).await;
                if switched.is_ok() {
                    self.keep_origin(&record.id, origin).await;
                }
                switched
            }
        };
        if result.is_ok() {
            self.note(
                &document.plugin,
                PluginLogLevel::Info,
                format!("loaded {release} from {}", origin.folder.display()),
            );
        }
        result
    }

    async fn keep_origin(&self, id: &str, origin: &FolderOrigin) {
        let folder = origin.folder.clone();
        let publisher = origin.publisher.clone();
        let _ = self
            .change(|state| {
                if let Some(record) = state.record_mut(id) {
                    if publisher.is_some() {
                        record.publisher = publisher;
                    }
                    if let Some(dev) = record.dev.as_mut() {
                        dev.folder = folder;
                    }
                }
            })
            .await;
        self.changed();
    }

    /// Puts a plugin not loaded before in place and starts it, then records it.
    async fn add_folder(
        &self,
        package: &FolderPackage,
        origin: &FolderOrigin,
        accounts: Vec<InstanceId>,
        release: super::release::Release,
        work: &super::service::Work<'_>,
    ) -> Result<(), ApiError> {
        let document = &package.document;
        let accounts = attachable(document.kind, accounts)?;
        let id = document.plugin.clone();
        let had_data = std::fs::symlink_metadata(self.layout.data(&id)).is_ok();
        let loaded = match self
            .prepare(Source::Folder(package), release, &work.cancel)
            .await
        {
            Ok(loaded) => loaded,
            Err(error) => {
                self.throw_away(&id, release, had_data).await;
                return Err(error);
            }
        };
        let now = self.now();
        let record = Record {
            id: id.clone(),
            slug: package.slug.clone(),
            name: loaded.manifest.name.clone(),
            names: loaded.manifest.names.clone(),
            kind: document.kind,
            native: document.native,
            tier: document.developer.tier,
            publisher: origin.publisher.clone(),
            current: release,
            previous: None,
            pending: None,
            trial: false,
            enabled: true,
            accounts,
            folders: Vec::new(),
            update: None,
            failed_update: None,
            maintenance: false,
            purged: None,
            installed_at: now,
            updated_at: now,
            dev: Some(FromFolder {
                slug: document.slug.clone(),
                folder: origin.folder.clone(),
                auto_reload: true,
                builds: release.build,
            }),
        };
        let started = if work.cancel.is_cancelled() {
            Err(None)
        } else {
            self.run(&record, &loaded).await.map_err(Some)
        };
        if let Err(reason) = started {
            self.runner.stop(&id, PluginGrantEnd::PluginStopped).await;
            self.throw_away(&id, release, had_data).await;
            return Err(match reason {
                None => cancelled(),
                Some(reason) => {
                    self.note(
                        &id,
                        PluginLogLevel::Error,
                        format!("{release} did not start: {reason}"),
                    );
                    start_failed(&reason)
                }
            });
        }
        let saved = self
            .change(|state| state.plugins.push(record.clone()))
            .await;
        if let Err(error) = saved {
            self.runner.stop(&id, PluginGrantEnd::PluginStopped).await;
            self.throw_away(&id, release, had_data).await;
            return Err(error);
        }
        self.set_loaded(&id, Some(Arc::clone(&loaded)));
        self.set_trouble(&id, None);
        self.changed();
        Ok(())
    }

    /// Removes the plugin `id` loaded from a folder at once: no seven days to restore it. Its
    /// data stays for the next folder loaded with its slug, unless `delete_data`, which also
    /// deletes what the sandbox kept of it.
    pub(crate) async fn remove_folder(&self, id: &str, delete_data: bool) -> Result<(), ApiError> {
        let slug = self
            .read(|state| {
                state
                    .record(id)
                    .filter(|record| record.dev.is_some())
                    .map(|record| record.slug.clone())
            })
            .ok_or_else(|| not_installed(id))?;
        self.cancel(&slug);
        let _lock = self.lock(&slug).await;
        if self.read(|state| state.record(id).is_none()) {
            return Err(not_installed(id));
        }
        self.runner.stop(id, PluginGrantEnd::PluginRemoved).await;
        self.change(|state| state.plugins.retain(|kept| kept.id != id))
            .await?;
        if delete_data {
            self.delete_everything(id, &slug).await;
        } else {
            self.delete_packages(id).await;
        }
        self.forget(id);
        let what = if delete_data {
            "removed with its data"
        } else {
            "removed; its data is kept for the next time its folder is loaded"
        };
        self.note(id, PluginLogLevel::Info, what);
        self.changed();
        Ok(())
    }
}

#[cfg(test)]
#[path = "folder_tests.rs"]
mod tests;
