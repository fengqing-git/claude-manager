//! What granted sessions need of the daemon, behind a trait so that their states and times can
//! be tested without one.

use std::path::PathBuf;
use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_model::Language;
use cm_platform::ipc::Stream;
use cm_proto::{ApiError, Event, PluginGrantsChanged};
use cm_store::PluginGrantRow;
use jiff::Timestamp;
use tokio::sync::watch;
use uuid::Uuid;

use super::Session;
use crate::daemon::Daemon;
use crate::origin::Origin;

#[async_trait]
pub(super) trait Ports: Send + Sync + 'static {
    /// The language the app shows.
    fn language(&self) -> Language;

    /// Whether someone is signed in to Claude Manager.
    fn is_signed_in(&self) -> bool;

    /// Tells the app's windows.
    fn publish(&self, changed: PluginGrantsChanged);

    /// Opens the app when no window of it on this computer listens.
    fn show_app(&self);

    /// How many windows of the app on this computer listen, as that changes.
    fn windows(&self) -> watch::Receiver<usize>;

    /// Where the session `id` takes its connections.
    fn endpoint(&self, id: Uuid) -> PathBuf;

    /// Serves a connection of `session` until either side ends it.
    async fn serve(&self, stream: Stream, session: Session);

    async fn save(&self, row: PluginGrantRow);

    /// The newest records first, at most `limit`.
    async fn saved(&self, limit: usize) -> Result<Vec<PluginGrantRow>, ApiError>;
}

/// The running daemon.
pub(super) struct DaemonPorts {
    daemon: Weak<Daemon>,
}

impl DaemonPorts {
    pub(super) fn new(daemon: &Arc<Daemon>) -> Self {
        Self {
            daemon: Arc::downgrade(daemon),
        }
    }
}

#[async_trait]
impl Ports for DaemonPorts {
    fn language(&self) -> Language {
        self.daemon
            .upgrade()
            .map_or(Language::En, |daemon| daemon.language())
    }

    fn is_signed_in(&self) -> bool {
        self.daemon
            .upgrade()
            .is_some_and(|daemon| daemon.auth.is_signed_in())
    }

    fn publish(&self, changed: PluginGrantsChanged) {
        if let Some(daemon) = self.daemon.upgrade() {
            daemon
                .events
                .publish(Event::PluginGrantsChanged(Box::new(changed)));
        }
    }

    fn show_app(&self) {
        if let Some(daemon) = self.daemon.upgrade() {
            daemon.logins.bring_up_app_unless_watched();
        }
    }

    fn windows(&self) -> watch::Receiver<usize> {
        self.daemon
            .upgrade()
            .map_or_else(|| watch::channel(0).1, |daemon| daemon.logins.listening())
    }

    fn endpoint(&self, id: Uuid) -> PathBuf {
        self.daemon
            .upgrade()
            .map_or_else(PathBuf::new, |daemon| daemon.paths.grant_socket(id))
    }

    async fn serve(&self, stream: Stream, session: Session) {
        if let Some(daemon) = self.daemon.upgrade() {
            crate::server::handle(daemon, stream, Origin::Granted(session)).await;
        }
    }

    async fn save(&self, row: PluginGrantRow) {
        let Some(daemon) = self.daemon.upgrade() else {
            return;
        };
        let saved = daemon
            .store
            .call(move |store| store.save_plugin_grant(&row, Timestamp::now()))
            .await;
        if let Err(error) = saved {
            tracing::warn!(code = %error.code, "could not write a granted session's record");
        }
    }

    async fn saved(&self, limit: usize) -> Result<Vec<PluginGrantRow>, ApiError> {
        let Some(daemon) = self.daemon.upgrade() else {
            return Ok(Vec::new());
        };
        daemon
            .store
            .call(move |store| store.plugin_grants(limit))
            .await
    }
}
