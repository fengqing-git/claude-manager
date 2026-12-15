//! The tools' [`Workbench`] in the running app: developer mode, the installer and the plugins'
//! logs.

use std::sync::Arc;

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::{ApiError, DevBuildResult, DevLogs, DevStatus, InstalledPlugin, PluginUsage};

use super::Workbench;
use crate::daemon::Daemon;
use crate::plugins::dev::DevMode;

pub(crate) struct DaemonBench {
    daemon: Arc<Daemon>,
    dev: Arc<DevMode>,
}

impl DaemonBench {
    /// `None` until developer mode has started.
    pub(crate) fn of(daemon: &Arc<Daemon>) -> Option<Self> {
        let dev = daemon.developer_mode.get().cloned()?;
        Some(Self {
            daemon: Arc::clone(daemon),
            dev,
        })
    }
}

#[async_trait]
impl Workbench for DaemonBench {
    fn status(&self) -> DevStatus {
        self.dev.status()
    }

    fn is_on(&self) -> bool {
        self.dev.is_on()
    }

    fn installed(&self) -> Vec<InstalledPlugin> {
        self.daemon
            .plugin_installs
            .get()
            .map(|installer| installer.view().plugins)
            .unwrap_or_default()
    }

    async fn accounts(&self) -> Vec<(InstanceId, String)> {
        self.daemon
            .store
            .call(|store| store.list_instances())
            .await
            .map(|instances| {
                instances
                    .into_iter()
                    .map(|instance| (instance.id, instance.name.as_str().to_owned()))
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn build(&self, folder: &str) -> Result<DevBuildResult, ApiError> {
        self.dev.build_folder(folder).await
    }

    async fn reload(&self, id: &str) -> Result<DevBuildResult, ApiError> {
        self.dev.reload(id).await
    }

    async fn install(&self, package: &str, accounts: Vec<InstanceId>) -> Result<(), ApiError> {
        self.dev.install(package, accounts).await
    }

    async fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), ApiError> {
        let installer = self
            .daemon
            .plugin_installs
            .get()
            .ok_or_else(|| ApiError::internal("plugins are not ready yet"))?;
        installer.set_enabled(id, enabled).await
    }

    async fn remove(&self, id: &str, delete_data: bool) -> Result<(), ApiError> {
        self.dev.remove(id, delete_data).await?;
        if delete_data {
            self.daemon.plugins.forget(id);
        }
        Ok(())
    }

    fn logs(&self, id: &str, after: Option<u64>) -> DevLogs {
        self.daemon.plugins.dev_logs(id, after).unwrap_or(DevLogs {
            lines: Vec::new(),
            last: 0,
            skipped: false,
        })
    }

    fn usage(&self, id: &str) -> Option<PluginUsage> {
        self.daemon.plugins.usage(id)
    }
}
