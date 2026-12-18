//! The windows' way to the running daemon and its app.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_model::{Appearance, LanguagePreference};
use cm_platform::Paths;
use cm_proto::{Event, PluginImage, PluginWindows};
use tokio::sync::watch;

use super::Around;
use crate::daemon::Daemon;

pub(crate) struct DaemonAround {
    daemon: Weak<Daemon>,
    paths: Paths,
}

impl DaemonAround {
    pub(crate) fn new(daemon: &Arc<Daemon>) -> Self {
        Self {
            daemon: Arc::downgrade(daemon),
            paths: daemon.paths.clone(),
        }
    }
}

#[async_trait]
impl Around for DaemonAround {
    fn new_socket(&self) -> PathBuf {
        self.paths.linked_window_socket(uuid::Uuid::new_v4())
    }

    fn show(&self, windows: PluginWindows) {
        if let Some(daemon) = self.daemon.upgrade() {
            daemon
                .events
                .publish(Event::PluginWindowsChanged(Box::new(windows)));
        }
    }

    fn listening(&self) -> watch::Receiver<usize> {
        match self.daemon.upgrade() {
            Some(daemon) => daemon.logins.listening(),
            // Its sender is gone: nobody will.
            None => watch::channel(0).1,
        }
    }

    async fn open_app(&self) -> bool {
        match self.daemon.upgrade() {
            Some(daemon) => daemon.logins.open_app_in_background().await,
            None => false,
        }
    }

    fn look(&self) -> (Appearance, LanguagePreference) {
        let Some(daemon) = self.daemon.upgrade() else {
            return (Appearance::System, LanguagePreference::System);
        };
        let preferences = daemon.preferences.borrow();
        (preferences.appearance, preferences.language)
    }

    async fn icon(&self, plugin: &str) -> Option<PluginImage> {
        let daemon = self.daemon.upgrade()?;
        daemon.plugin_installs.get()?.icon(plugin).await.ok()
    }
}
