//! Turning plugins off and on (`plugin.setEnabled`), attaching account-level plugins to
//! accounts (`plugin.setAccounts`), and letting go of accounts that are deleted.

use cm_model::InstanceId;
use cm_proto::{ApiError, PluginGrantEnd, PluginKind, PluginLogLevel};

use super::adding::blocked;
use super::ports::RunState;
use super::service::{Installer, guard, not_installed, start_failed};
use super::state::Record;

impl Installer {
    pub(crate) async fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), ApiError> {
        let slug = self
            .read(|state| state.record(id).map(|record| record.slug.clone()))
            .ok_or_else(|| not_installed(id))?;
        let _lock = self.lock(&slug).await;
        let mut record = self
            .read(|state| state.record(id).cloned())
            .ok_or_else(|| not_installed(id))?;
        if enabled && !self.source_allows(&record) {
            return Err(super::folder::developer_mode_off());
        }
        if record.enabled == enabled {
            return Ok(());
        }
        if !enabled {
            self.runner.stop(id, PluginGrantEnd::PluginDisabled).await;
            self.change(|state| set(state.record_mut(id), |record| record.enabled = false))
                .await?;
            self.note(id, PluginLogLevel::Info, "turned off");
            self.changed();
            return Ok(());
        }
        if let Some(reason) = &record.purged {
            return Err(blocked(reason));
        }
        if let Some(block) = self.block_of(&record, &record.current.version.to_string()) {
            return Err(blocked(&block.reason));
        }
        let loaded = match self.loaded(id) {
            Some(loaded) => loaded,
            None => self
                .load(&record, record.current)
                .await
                .map_err(|trouble| start_failed(&trouble))?,
        };
        record.enabled = true;
        if let Err(reason) = self.run(&record, &loaded).await {
            self.runner.stop(id, PluginGrantEnd::PluginStopped).await;
            self.note(
                id,
                PluginLogLevel::Error,
                format!("did not start: {reason}"),
            );
            return Err(start_failed(&reason));
        }
        self.set_loaded(id, Some(loaded));
        self.set_trouble(id, None);
        self.change(|state| set(state.record_mut(id), |record| record.enabled = true))
            .await?;
        self.note(id, PluginLogLevel::Info, "turned on");
        self.changed();
        Ok(())
    }

    /// Starts `record` when it is on, allowed, read and not running, and someone is signed in:
    /// at a start, when the blocklist lets it go, and when someone signs in.
    pub(super) async fn start_if_stopped(&self, record: &Record) {
        let id = record.id.as_str();
        if !record.enabled
            || record.purged.is_some()
            || self.is_working(&record.slug)
            || !self.may_run()
            || !self.source_allows(record)
        {
            return;
        }
        if self
            .block_of(record, &record.current.version.to_string())
            .is_some()
        {
            return;
        }
        let Some(loaded) = self.loaded(id) else {
            return;
        };
        let is_stopped = self
            .runner
            .status(id)
            .is_none_or(|status| status.state == RunState::Stopped);
        if !is_stopped {
            return;
        }
        match self.run(record, &loaded).await {
            Ok(()) => self.set_trouble(id, None),
            Err(reason) => {
                self.note(
                    id,
                    PluginLogLevel::Error,
                    format!("did not start: {reason}"),
                );
                self.set_trouble(id, Some(reason));
            }
        }
    }

    /// Attaches an account-level plugin to `accounts`, which exist, in place of those before;
    /// a running plugin starts again with them.
    pub(crate) async fn set_accounts(
        &self,
        id: &str,
        mut accounts: Vec<InstanceId>,
    ) -> Result<(), ApiError> {
        let slug = self
            .read(|state| state.record(id).map(|record| record.slug.clone()))
            .ok_or_else(|| not_installed(id))?;
        let _lock = self.lock(&slug).await;
        let mut record = self
            .read(|state| state.record(id).cloned())
            .ok_or_else(|| not_installed(id))?;
        if record.kind != PluginKind::Account {
            return Err(ApiError::invalid_request(
                "an app-level plugin is not attached to accounts",
            )
            .with_param("field", "plugin"));
        }
        let mut seen = Vec::new();
        accounts.retain(|account| {
            let is_new = !seen.contains(account);
            seen.push(*account);
            is_new
        });
        if record.accounts == accounts {
            return Ok(());
        }
        record.accounts.clone_from(&accounts);
        self.change(|state| set(state.record_mut(id), |kept| kept.accounts = accounts))
            .await?;
        self.restart(&record).await;
        self.changed();
        Ok(())
    }

    /// The folders the person picked for the conversations of `id`, already checked to be
    /// shared ones, in place of those before. The plugin goes on running.
    pub(crate) async fn set_folders(&self, id: &str, folders: Vec<String>) -> Result<(), ApiError> {
        let slug = self
            .read(|state| state.record(id).map(|record| record.slug.clone()))
            .ok_or_else(|| not_installed(id))?;
        let _lock = self.lock(&slug).await;
        let is_same = self
            .read(|state| state.record(id).map(|record| record.folders == folders))
            .ok_or_else(|| not_installed(id))?;
        if is_same {
            return Ok(());
        }
        self.change(|state| set(state.record_mut(id), |kept| kept.folders = folders))
            .await?;
        self.changed();
        Ok(())
    }

    /// The folders the person picked for the conversations of `id`; none for a plugin not
    /// installed.
    pub(crate) fn folders_of(&self, id: &str) -> Vec<String> {
        self.read(|state| state.record(id).map(|record| record.folders.clone()))
            .or_else(|| guard(&self.starting_folders).get(id).cloned())
            .unwrap_or_default()
    }

    /// Lets go of a deleted account: no plugin stays attached to it.
    pub(crate) async fn account_removed(&self, account: InstanceId) {
        self.forget_accounts(|candidate| candidate == account).await;
    }

    /// Lets go of every account `exists` no longer knows, as after missing the news of some.
    pub(crate) async fn forget_missing_accounts(&self, exists: impl Fn(InstanceId) -> bool) {
        self.forget_accounts(|account| !exists(account)).await;
    }

    async fn forget_accounts(&self, gone: impl Fn(InstanceId) -> bool) {
        let affected: Vec<Record> = self.read(|state| {
            state
                .plugins
                .iter()
                .filter(|record| record.accounts.iter().any(|account| gone(*account)))
                .cloned()
                .collect()
        });
        let removed_ones = self.read(|state| {
            state
                .removed
                .iter()
                .any(|removed| removed.accounts.iter().any(|account| gone(*account)))
        });
        if affected.is_empty() && !removed_ones {
            return;
        }
        let _ = self
            .change(|state| {
                for record in &mut state.plugins {
                    record.accounts.retain(|account| !gone(*account));
                }
                for removed in &mut state.removed {
                    removed.accounts.retain(|account| !gone(*account));
                }
            })
            .await;
        for mut record in affected {
            let _lock = self.lock(&record.slug).await;
            record.accounts.retain(|account| !gone(*account));
            self.restart(&record).await;
        }
        self.changed();
    }

    /// Starts a running plugin again, as with a new grant.
    async fn restart(&self, record: &Record) {
        let id = record.id.as_str();
        let runs = self
            .runner
            .status(id)
            .is_some_and(|status| status.state != RunState::Stopped);
        let Some(loaded) = self.loaded(id).filter(|_| runs && record.enabled) else {
            return;
        };
        if let Err(reason) = self.run(record, &loaded).await {
            self.note(
                id,
                PluginLogLevel::Error,
                format!("did not start again: {reason}"),
            );
        }
    }
}

fn set(record: Option<&mut Record>, apply: impl FnOnce(&mut Record)) {
    if let Some(record) = record {
        apply(record);
    }
}
