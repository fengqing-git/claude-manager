//! Removing plugins (`plugin.uninstall`): stopped, their packages deleted, their data kept for
//! seven days to restore them and then deleted too, with what the sandbox kept of them. And
//! what the store's blocklist does: stopping a plugin, or removing it with its data at once.

use cm_proto::{ApiError, PLUGIN_RESTORE_DAYS, PluginBlockAction, PluginGrantEnd, PluginLogLevel};
use jiff::SignedDuration;
use tokio::sync::OwnedMutexGuard;

use super::layout::remove_tree;
use super::names::is_plugin_id;
use super::ports::RunState;
use super::prepare::blocking;
use super::service::{Installer, io_failed, not_installed};
use super::state::Removed;

impl Installer {
    /// Stops the plugin `id` and deletes its package; its data stays for
    /// [`PLUGIN_RESTORE_DAYS`] days.
    pub(crate) async fn uninstall(&self, id: &str) -> Result<(), ApiError> {
        let (slug, from_folder) = self
            .read(|state| {
                state
                    .record(id)
                    .map(|record| (record.slug.clone(), record.dev.is_some()))
            })
            .ok_or_else(|| not_installed(id))?;
        if from_folder {
            return self.remove_folder(id, false).await;
        }
        self.cancel(&slug);
        let _lock = self.lock(&slug).await;
        let record = self
            .read(|state| state.record(id).cloned())
            .ok_or_else(|| not_installed(id))?;
        self.runner.stop(id, PluginGrantEnd::PluginRemoved).await;
        let removed_at = self.now();
        let restorable_until = removed_at
            .checked_add(SignedDuration::from_hours(
                24 * i64::from(PLUGIN_RESTORE_DAYS),
            ))
            .unwrap_or(removed_at);
        let (name, names) = self.loaded(id).map_or_else(
            || (record.name.clone(), record.names.clone()),
            |loaded| (loaded.manifest.name.clone(), loaded.manifest.names.clone()),
        );
        let keeps_data = record.purged.is_none();
        self.change(|state| {
            state.plugins.retain(|kept| kept.id != record.id);
            state.removed.retain(|kept| kept.id != record.id);
            if keeps_data {
                state.removed.insert(
                    0,
                    Removed {
                        id: record.id.clone(),
                        slug: record.slug.clone(),
                        name,
                        names,
                        version: record.current.version.to_string(),
                        publisher: record.publisher.clone(),
                        accounts: record.accounts.clone(),
                        enabled: record.enabled,
                        installed_at: record.installed_at,
                        removed_at,
                        restorable_until,
                    },
                );
            }
        })
        .await?;
        self.delete_packages(id).await;
        self.forget(id);
        if keeps_data {
            self.store.report_removed(&slug);
            self.note(
                id,
                PluginLogLevel::Info,
                "removed; its data is kept for restoring",
            );
        }
        self.changed();
        Ok(())
    }

    /// Deletes the data of plugins removed long enough ago.
    pub(crate) async fn purge_expired(&self) {
        let now = self.now();
        let expired: Vec<(String, String)> = self.read(|state| {
            state
                .removed
                .iter()
                .filter(|removed| removed.restorable_until <= now)
                .filter(|removed| state.record(&removed.id).is_none())
                .map(|removed| (removed.id.clone(), removed.slug.clone()))
                .collect()
        });
        if expired.is_empty() {
            return;
        }
        for (id, slug) in &expired {
            self.delete_everything(id, slug).await;
        }
        let _ = self
            .change(|state| {
                state
                    .removed
                    .retain(|removed| !expired.iter().any(|(id, _)| *id == removed.id))
            })
            .await;
        self.changed();
    }

    /// Deletes removed plugins' data once kept long enough, until the daemon stops.
    pub(crate) async fn follow_purges(self: std::sync::Arc<Self>) {
        loop {
            tokio::time::sleep(self.timing.purge_every).await;
            self.purge_expired().await;
        }
    }

    /// Deletes every release of `id`, keeping its data.
    pub(super) async fn delete_packages(&self, id: &str) {
        let folder = self.layout.plugin(id);
        let deleted = blocking(move || {
            let entries = match std::fs::read_dir(&folder) {
                Ok(entries) => entries,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(error) => return Err(io_failed("could not read a plugin's folder", &error)),
            };
            for entry in entries.flatten() {
                if entry.file_name() != "data" {
                    remove_tree(&entry.path())
                        .map_err(|error| io_failed("could not delete a release", &error))?;
                }
            }
            Ok(())
        })
        .await;
        if deleted.is_err() {
            tracing::warn!(
                plugin = id,
                "part of a removed plugin's package is left on disk"
            );
        }
    }

    /// Deletes everything of the plugin `id` for good: its folder with its data, and what the
    /// sandbox kept of it (`slug`) unless another plugin here goes by the same slug.
    pub(super) async fn delete_everything(&self, id: &str, slug: &str) {
        if !is_plugin_id(id) {
            return;
        }
        let folder = self.layout.plugin(id);
        let deleted = blocking(move || {
            remove_tree(&folder).map_err(|error| io_failed("could not delete a plugin", &error))
        })
        .await;
        if deleted.is_err() {
            tracing::warn!(plugin = id, "part of a deleted plugin is left on disk");
        }
        let shared = self.read(|state| {
            state
                .plugins
                .iter()
                .any(|record| record.slug == slug && record.id != id && record.purged.is_none())
        });
        if shared {
            return;
        }
        if let Err(reason) = self.sandboxes.delete(slug).await {
            tracing::warn!(plugin = id, %reason, "the plugin's sandbox is left on this computer");
        }
    }

    /// Follows the store's blocklist until the daemon stops: whenever a newer one is adopted,
    /// every plugin is checked again.
    pub(crate) async fn follow_blocklist(self: std::sync::Arc<Self>) {
        let mut changes = self.store.blocklist_changes();
        loop {
            self.apply_blocklist().await;
            if changes.changed().await.is_err() {
                return;
            }
        }
    }

    /// Stops what the blocklist disables, removes what it uninstalls with its data, and starts
    /// what it does not stop. It goes by the list the store client adopted last, kept on this
    /// computer: not being signed in, or the store being closed or out of reach, changes
    /// nothing.
    pub(crate) async fn apply_blocklist(&self) {
        let plugins: Vec<(String, String)> = self.read(|state| {
            state
                .plugins
                .iter()
                .map(|record| (record.id.clone(), record.slug.clone()))
                .collect()
        });
        for (id, slug) in plugins {
            if let Some(lock) = self.try_lock(&slug) {
                self.apply_block(&id, lock).await;
                continue;
            }
            // Being installed or updated: checked as soon as that ends, holding up no other.
            self.check_block_next(&id, &slug);
        }
        let doomed: Vec<(String, String)> = self.read(|state| {
            state
                .removed
                .iter()
                .filter(|removed| {
                    self.store
                        .blocked(&removed.id, &removed.version)
                        .is_some_and(|block| block.action == PluginBlockAction::Uninstall)
                })
                .map(|removed| (removed.id.clone(), removed.slug.clone()))
                .collect()
        });
        for (id, slug) in &doomed {
            self.delete_everything(id, slug).await;
        }
        if !doomed.is_empty() {
            let _ = self
                .change(|state| {
                    state
                        .removed
                        .retain(|removed| !doomed.iter().any(|(id, _)| *id == removed.id))
                })
                .await;
        }
        self.changed();
    }

    /// Does what the blocklist says of the plugin `id` once the change of it under way ends.
    pub(super) fn check_block_next(&self, id: &str, slug: &str) {
        let Some(installer) = self.me() else {
            return;
        };
        let (id, slug) = (id.to_owned(), slug.to_owned());
        tokio::spawn(async move {
            let lock = installer.lock(&slug).await;
            installer.apply_block(&id, lock).await;
            installer.changed();
        });
    }

    /// What the blocklist says of the plugin `id`, done while its change lock is held.
    async fn apply_block(&self, id: &str, _lock: OwnedMutexGuard<()>) {
        let Some(record) = self.read(|state| state.record(id).cloned()) else {
            return;
        };
        let version = record.current.version.to_string();
        let block = self.block_of(&record, &version);
        match (block, &record.purged) {
            (Some(block), None) if block.action == PluginBlockAction::Uninstall => {
                self.runner.stop(id, PluginGrantEnd::PluginBlocked).await;
                self.delete_everything(id, &record.slug).await;
                let reason = block.reason.clone();
                let _ = self
                    .change(|state| {
                        if let Some(record) = state.record_mut(id) {
                            record.purged = Some(reason);
                            record.previous = None;
                            record.pending = None;
                            record.trial = false;
                            record.update = None;
                            record.failed_update = None;
                        }
                    })
                    .await;
                self.forget(id);
                self.store.report_removed(&record.slug);
                self.note(
                    id,
                    PluginLogLevel::Warn,
                    format!(
                        "removed with its data by the store's blocklist: {}",
                        block.reason
                    ),
                );
            }
            (Some(block), None) => {
                let runs = self
                    .runner
                    .status(id)
                    .is_some_and(|status| status.state != RunState::Stopped);
                if runs {
                    self.runner.stop(id, PluginGrantEnd::PluginBlocked).await;
                    self.note(
                        id,
                        PluginLogLevel::Warn,
                        format!("stopped by the store's blocklist: {}", block.reason),
                    );
                }
            }
            (None, Some(_)) => {
                let _ = self
                    .change(|state| state.plugins.retain(|kept| kept.id != id))
                    .await;
            }
            (None, None) => self.start_if_stopped(&record).await,
            (Some(_), Some(_)) => {}
        }
    }
}

#[cfg(test)]
#[path = "removing_tests.rs"]
mod tests;
