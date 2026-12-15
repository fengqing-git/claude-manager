//! The tools' [`Backing`] in the running app.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::DevAccess;
use tokio::sync::watch;

use super::Backing;
use crate::daemon::Daemon;
use crate::developer::api::{MemberApi, StoreApi};
use crate::plugins::dev::tools::{DaemonBench, Workbench};

pub(crate) struct DaemonBacking {
    daemon: Weak<Daemon>,
}

impl DaemonBacking {
    pub(crate) fn new(daemon: Weak<Daemon>) -> Self {
        Self { daemon }
    }
}

#[async_trait]
impl Backing for DaemonBacking {
    fn access(&self) -> watch::Receiver<DevAccess> {
        match self
            .daemon
            .upgrade()
            .and_then(|daemon| daemon.developer_mode.get().cloned())
        {
            Some(dev) => dev.access(),
            // Never changes: its sender is gone.
            None => watch::channel(DevAccess::Checking).1,
        }
    }

    fn store_open(&self) -> watch::Receiver<bool> {
        match self.daemon.upgrade() {
            Some(daemon) => daemon.app_store.openness(),
            None => watch::channel(false).1,
        }
    }

    async fn recheck(&self) {
        let dev = self
            .daemon
            .upgrade()
            .and_then(|daemon| daemon.developer_mode.get().cloned());
        if let Some(dev) = dev {
            dev.recheck().await;
        }
    }

    fn store(&self) -> Arc<dyn StoreApi> {
        match self.daemon.upgrade() {
            Some(daemon) => Arc::new(MemberApi::new(Arc::clone(&daemon.auth))),
            None => Arc::new(Gone),
        }
    }

    fn bench(&self) -> Option<Arc<dyn Workbench>> {
        let daemon = self.daemon.upgrade()?;
        let bench = DaemonBench::of(&daemon)?;
        Some(Arc::new(bench))
    }

    async fn shared_folders(&self, instance: InstanceId) -> Vec<PathBuf> {
        let Some(daemon) = self.daemon.upgrade() else {
            return Vec::new();
        };
        daemon
            .store
            .call(|store| store.list_folders())
            .await
            .map(|folders| super::super::shared_folders(&folders, instance))
            .unwrap_or_default()
    }

    fn home(&self) -> Option<PathBuf> {
        cm_platform::user_home_dir().ok()
    }
}

/// The store once the app is closing.
struct Gone;

#[async_trait]
impl StoreApi for Gone {
    async fn send(
        &self,
        _request: crate::developer::api::Request,
    ) -> Result<serde_json::Value, crate::auth::Refusal> {
        Err(crate::developer::api::local(cm_proto::ApiError::internal(
            "Claude Manager is closing",
        )))
    }
}
