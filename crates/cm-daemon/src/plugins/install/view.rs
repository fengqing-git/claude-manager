//! What the app shows of the plugins here (`plugin.list`, the `plugin.changed` event), and each
//! plugin's log (`plugin.logs`).

use std::sync::{Arc, Weak};

use cm_model::Language;
use cm_proto::{
    ApiError, InstalledDevSource, InstalledPlugin, InstalledPlugins, MAX_PLUGIN_LOG_LINES,
    PluginAbilities, PluginBlock, PluginBlockAction, PluginFailedUpdate, PluginKind, PluginLogLine,
    PluginState, PluginVersion, RemovedPlugin,
};
use tokio::sync::watch;

use super::loaded::may_float;
use super::ports::{RunState, RunStatus};
use super::service::{Installer, not_installed};
use super::state::Record;
use crate::app_store;

/// Lines `plugin.logs` answers when it is not told how many.
const DEFAULT_LOG_LINES: u32 = 200;

impl Installer {
    /// Tells the app's windows again whenever its language changes, until `changes` ends: the
    /// names and pages they show are in it.
    pub(super) async fn follow_language<T>(self: Arc<Self>, mut changes: watch::Receiver<T>) {
        let mut shown = self.language();
        while changes.changed().await.is_ok() {
            let language = self.language();
            if language != shown {
                shown = language;
                self.changed();
            }
        }
    }

    pub(crate) fn view(&self) -> InstalledPlugins {
        let language = self.language();
        let (records, removed, auto_update, checked_at) = self.read(|state| {
            (
                state.plugins.clone(),
                state.removed.clone(),
                state.auto_update,
                state.checked_at,
            )
        });
        InstalledPlugins {
            plugins: records
                .iter()
                .map(|record| self.plugin_view(record, language))
                .collect(),
            removed: removed
                .into_iter()
                .map(|removed| RemovedPlugin {
                    name: removed.name_in(language),
                    id: removed.id,
                    slug: removed.slug,
                    version: removed.version,
                    removed_at: removed.removed_at,
                    restorable_until: removed.restorable_until,
                })
                .collect(),
            auto_update,
            checked_at,
        }
    }

    fn plugin_view(&self, record: &Record, language: Language) -> InstalledPlugin {
        let blocked = match &record.purged {
            Some(reason) => Some(PluginBlock {
                action: PluginBlockAction::Uninstall,
                reason: reason.clone(),
            }),
            None => self.block_of(record, &record.current.version.to_string()),
        };
        let loaded = self.loaded(&record.id);
        let (name, abilities, placements) = match &loaded {
            Some(loaded) => (
                loaded.manifest.name_in(language),
                app_store::abilities(&loaded.document, &loaded.manifest.whys(), language),
                loaded
                    .manifest
                    .placements_in(language, may_float(&loaded.document)),
            ),
            None => (
                record.name_in(language),
                PluginAbilities::default(),
                Vec::new(),
            ),
        };
        InstalledPlugin {
            id: record.id.clone(),
            slug: record.slug.clone(),
            name,
            version: record.current.version.to_string(),
            build: record.current.build,
            kind: record.kind,
            native: record.native,
            tier: record.tier,
            publisher: record.publisher.clone(),
            enabled: record.enabled,
            state: self.state_of(record, blocked.is_some()),
            blocked,
            accounts: match record.kind {
                PluginKind::Account => record.accounts.clone(),
                PluginKind::App => Vec::new(),
            },
            folders: record.folders.clone(),
            abilities,
            placements,
            update: record.update.map(|update| PluginVersion {
                version: update.version.to_string(),
                build: update.build,
            }),
            maintenance: record.maintenance,
            installed_at: record.installed_at,
            updated_at: record.updated_at,
            failed_update: record
                .failed_update
                .as_ref()
                .filter(|failed| record.update == Some(failed.release))
                .map(|failed| PluginFailedUpdate {
                    version: failed.release.version.to_string(),
                    build: failed.release.build,
                    at: failed.at,
                    reason: failed.failure,
                }),
            updating: self.is_working(&record.slug),
            dev: record.dev.as_ref().map(|dev| InstalledDevSource {
                slug: dev.slug.clone(),
                folder: dev.folder.to_string_lossy().into_owned(),
            }),
        }
    }

    fn state_of(&self, record: &Record, is_blocked: bool) -> PluginState {
        if record.purged.is_some() || is_blocked || !record.enabled || !self.source_allows(record) {
            return PluginState::Stopped;
        }
        if record.pending.is_some() {
            return PluginState::Starting;
        }
        let has_trouble = self.trouble(&record.id).is_some();
        match self.runner.status(&record.id) {
            Some(status) => shown(&status, has_trouble),
            None if has_trouble => PluginState::Failed,
            None => PluginState::Stopped,
        }
    }

    /// The newest lines of the plugin's log and the installer's notes on it, oldest first.
    pub(crate) fn logs(
        &self,
        id: &str,
        lines: Option<u32>,
    ) -> Result<Vec<PluginLogLine>, ApiError> {
        let known = self.read(|state| {
            state.record(id).is_some() || state.removed.iter().any(|removed| removed.id == id)
        });
        if !known {
            return Err(not_installed(id));
        }
        let lines = usize::try_from(
            lines
                .unwrap_or(DEFAULT_LOG_LINES)
                .clamp(1, MAX_PLUGIN_LOG_LINES),
        )
        .unwrap_or(usize::MAX);
        let mut all = self.runner.log(id, lines);
        all.extend(self.notes(id));
        all.sort_by_key(|line| line.at);
        let skip = all.len().saturating_sub(lines);
        Ok(all.split_off(skip))
    }

    /// Tells the app whenever the plugin's process starts, fails or stops, until it is started
    /// again some other way.
    pub(super) fn follow_status(&self, id: &str) {
        let Some(mut changes) = self.runner.watch(id) else {
            return;
        };
        let weak: Weak<Self> = self.weak();
        let mut last = shown(&changes.borrow_and_update(), false);
        let task = tokio::spawn(async move {
            while changes.changed().await.is_ok() {
                let now = shown(&changes.borrow_and_update(), false);
                if now == last {
                    continue;
                }
                last = now;
                match weak.upgrade() {
                    Some(installer) => installer.changed(),
                    None => return,
                }
            }
        });
        self.replace_follower(id, task.abort_handle());
    }
}

fn shown(status: &RunStatus, has_trouble: bool) -> PluginState {
    match status.state {
        RunState::Running => PluginState::Running,
        RunState::Starting | RunState::Waiting => PluginState::Starting,
        RunState::Failed(_) => PluginState::Failed,
        RunState::Stopped if has_trouble => PluginState::Failed,
        RunState::Stopped => PluginState::Stopped,
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
