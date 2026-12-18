//! Installing a plugin from the store (`plugin.install`), and bringing back one removed in the
//! last seven days with its data (`plugin.restore`).

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, PluginGrantEnd, PluginKind, PluginLogLevel, PluginPhase};
use jiff::Timestamp;

use super::checks;
use super::layout::remove_tree;
use super::loaded::Loaded;
use super::names::is_slug;
use super::prepare::{Source, blocking};
use super::release::Release;
use super::service::{Installer, Work, cancelled, guard, io_failed, not_installed, start_failed};
use super::state::{Record, Removed};
use crate::app_store::StorePackage;

impl Installer {
    /// Installs the package `plugin.preview` showed (`package`, its SHA-256) and starts it;
    /// answers once it runs. An account-level plugin is attached to `accounts`, which exist.
    pub(crate) async fn install(
        &self,
        slug: &str,
        package: &str,
        accounts: Vec<InstanceId>,
    ) -> Result<(), ApiError> {
        self.install_with(slug, package, accounts, Vec::new()).await
    }

    /// [`Self::install`], recording `folders` (shared ones, checked) for its conversations
    /// before it starts, so that it may open one as soon as it runs.
    pub(crate) async fn install_with(
        &self,
        slug: &str,
        package: &str,
        accounts: Vec<InstanceId>,
        folders: Vec<String>,
    ) -> Result<(), ApiError> {
        if !is_slug(slug) {
            return Err(ApiError::not_found("plugin", slug));
        }
        let work = self.begin(slug)?;
        let _lock = self.lock(slug).await;
        if self.read(|state| state.by_slug(slug).is_some()) {
            return Err(ApiError::invalid_request("the plugin is already installed")
                .with_param("field", "slug"));
        }
        let fetched = tokio::select! {
            biased;
            () = work.cancel.cancelled() => return Err(cancelled()),
            fetched = self.store.package(slug, None) => fetched?,
        };
        if fetched.document.package.sha256 != package {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the store has another package of the plugin now",
            ));
        }
        let accounts = attachable(fetched.document.kind, accounts)?;
        self.add(&fetched, accounts, folders, None, &work).await
    }

    /// Installs the store's current release of the plugin `id` removed in the last seven days,
    /// with its data, accounts (those that still exist) and switch.
    pub(crate) async fn restore(
        &self,
        id: &str,
        exists: impl Fn(InstanceId) -> bool,
    ) -> Result<(), ApiError> {
        let now = self.now();
        let removed = |state: &super::state::State| {
            state
                .removed
                .iter()
                .find(|removed| removed.id == id && removed.restorable_until > now)
                .cloned()
        };
        let slug = self
            .read(removed)
            .map(|removed| removed.slug)
            .ok_or_else(|| not_installed(id))?;
        let work = self.begin(&slug)?;
        let _lock = self.lock(&slug).await;
        let mut removed = self.read(removed).ok_or_else(|| not_installed(id))?;
        let fetched = tokio::select! {
            biased;
            () = work.cancel.cancelled() => return Err(cancelled()),
            fetched = self.store.package(&slug, None) => fetched?,
        };
        if fetched.document.plugin != removed.id {
            return Err(checks::invalid(
                "plugin",
                "the store's package is of another plugin",
            ));
        }
        removed.accounts.retain(|account| exists(*account));
        let accounts = match fetched.document.kind {
            PluginKind::Account => removed.accounts.clone(),
            PluginKind::App => Vec::new(),
        };
        self.add(&fetched, accounts, Vec::new(), Some(&removed), &work)
            .await
    }

    /// Puts `package` in place and starts it, then records it as installed. Whatever fails on
    /// the way leaves nothing of it behind but data it had before.
    async fn add(
        &self,
        package: &StorePackage,
        accounts: Vec<InstanceId>,
        folders: Vec<String>,
        restored: Option<&Removed>,
        work: &Work<'_>,
    ) -> Result<(), ApiError> {
        let document = &package.document;
        let release = checks::check(document, &document.slug, None, self.here)?;
        if let Some(block) = self.store.blocked(&document.plugin, &document.version) {
            return Err(blocked(&block.reason));
        }
        let had_data = restored.is_some()
            || self.read(|state| {
                state
                    .removed
                    .iter()
                    .any(|removed| removed.id == document.plugin)
            })
            || std::fs::symlink_metadata(self.layout.data(&document.plugin)).is_ok();
        let loaded = match self
            .prepare(Source::Store(package), release, &work.cancel)
            .await
        {
            Ok(loaded) => loaded,
            Err(error) => {
                self.throw_away(&document.plugin, release, had_data).await;
                return Err(error);
            }
        };
        // The blocklist may have named it while it downloaded.
        if let Some(block) = self.store.blocked(&document.plugin, &document.version) {
            self.throw_away(&document.plugin, release, had_data).await;
            return Err(blocked(&block.reason));
        }
        let now = self.now();
        let record = new_record(&loaded, accounts, folders, restored, now);
        // Until its record is saved, below, or it gives way.
        let _starting = StartingFolders::new(self, &record);
        if record.enabled {
            self.progress
                .phase(
                    &self.events,
                    &record.slug,
                    PluginPhase::Starting,
                    document.package.size,
                )
                .await;
            let started = if work.cancel.is_cancelled() {
                Err(None)
            } else {
                self.run(&record, &loaded).await.map_err(Some)
            };
            if let Err(reason) = started {
                let why = PluginGrantEnd::PluginStopped;
                self.runner.stop(&record.id, why).await;
                self.throw_away(&record.id, release, had_data).await;
                return Err(match reason {
                    None => cancelled(),
                    Some(reason) => {
                        self.note(
                            &record.id,
                            PluginLogLevel::Error,
                            format!("{release} did not start: {reason}"),
                        );
                        start_failed(&reason)
                    }
                });
            }
        }
        let id = record.id.clone();
        let saved = self
            .change(|state| {
                state.take_removed(&record.id);
                state.plugins.push(record.clone());
            })
            .await;
        if let Err(error) = saved {
            self.runner.stop(&id, PluginGrantEnd::PluginStopped).await;
            self.throw_away(&id, release, had_data).await;
            return Err(error);
        }
        self.set_loaded(&id, Some(Arc::clone(&loaded)));
        self.set_trouble(&id, None);
        self.store.report_installed(&record.slug, &document.version);
        let what = if restored.is_some() {
            "restored"
        } else {
            "installed"
        };
        self.note(&id, PluginLogLevel::Info, format!("{what} {release}"));
        self.changed();
        // A blocklist adopted while it started did not find it among the installed ones.
        if self.store.blocked(&id, &document.version).is_some() {
            self.check_block_next(&id, &record.slug);
        }
        Ok(())
    }

    /// Removes a release that will not be installed after all, and with it the plugin's folder
    /// unless it holds data from before.
    pub(super) async fn throw_away(&self, id: &str, release: Release, had_data: bool) {
        let folder = if had_data {
            self.layout.release(id, release)
        } else {
            self.layout.plugin(id)
        };
        let removed = blocking(move || {
            remove_tree(&folder).map_err(|error| io_failed("could not remove a release", &error))
        })
        .await;
        if removed.is_err() {
            tracing::warn!(
                plugin = id,
                "a release that was not installed is left on disk"
            );
        }
    }
}

/// The accounts a plugin of `kind` is installed for: at least one for an account-level plugin,
/// none for an app-level one.
pub(super) fn attachable(
    kind: PluginKind,
    mut accounts: Vec<InstanceId>,
) -> Result<Vec<InstanceId>, ApiError> {
    let mut seen = Vec::with_capacity(accounts.len());
    accounts.retain(|account| {
        let is_new = !seen.contains(account);
        seen.push(*account);
        is_new
    });
    let fits = match kind {
        PluginKind::Account => !accounts.is_empty(),
        PluginKind::App => accounts.is_empty(),
    };
    if fits {
        Ok(accounts)
    } else {
        Err(ApiError::invalid_request(match kind {
            PluginKind::Account => "an account-level plugin is attached to at least one account",
            PluginKind::App => "an app-level plugin is not attached to accounts",
        })
        .with_param("field", "accounts"))
    }
}

pub(super) fn blocked(reason: &str) -> ApiError {
    ApiError::new(
        ErrorCode::PluginBlocked,
        "the store's blocklist stops this plugin",
    )
    .with_param("reason", reason)
}

fn new_record(
    loaded: &Loaded,
    accounts: Vec<InstanceId>,
    folders: Vec<String>,
    restored: Option<&Removed>,
    now: Timestamp,
) -> Record {
    let document = &loaded.document;
    Record {
        id: document.plugin.clone(),
        slug: document.slug.clone(),
        name: loaded.manifest.name.clone(),
        names: loaded.manifest.names.clone(),
        kind: document.kind,
        native: document.native,
        tier: document.developer.tier,
        publisher: restored.and_then(|removed| removed.publisher.clone()),
        current: loaded.release,
        previous: None,
        pending: None,
        trial: false,
        enabled: restored.is_none_or(|removed| removed.enabled),
        accounts,
        folders,
        update: None,
        failed_update: None,
        maintenance: false,
        purged: None,
        installed_at: restored.map_or(now, |removed| removed.installed_at),
        updated_at: now,
        dev: None,
    }
}

#[cfg(test)]
#[path = "adding_tests.rs"]
mod tests;

/// The picked folders of a plugin being installed, readable while it starts.
struct StartingFolders<'a> {
    installer: &'a Installer,
    id: String,
}

impl<'a> StartingFolders<'a> {
    fn new(installer: &'a Installer, record: &Record) -> Self {
        guard(&installer.starting_folders).insert(record.id.clone(), record.folders.clone());
        Self {
            installer,
            id: record.id.clone(),
        }
    }
}

impl Drop for StartingFolders<'_> {
    fn drop(&mut self) {
        guard(&self.installer.starting_folders).remove(&self.id);
    }
}
