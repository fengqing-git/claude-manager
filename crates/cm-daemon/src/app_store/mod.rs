//! The plugin store's client (`docs/app-store.md`): what the app shows of the store, asked of
//! the Claude Manager server as the signed-in person and checked before anything uses it; the
//! signed packages the install side installs; the blocklist that stops plugins; and the install
//! reports the store counts.
//!
//! What installing and updating use: [`AppStore::opened`], [`AppStore::package`],
//! [`AppStore::download`], [`AppStore::verify`], [`AppStore::blocked`],
//! [`AppStore::blocklist_changes`], [`AppStore::report_installed`],
//! [`AppStore::report_removed`], [`AppStore::license`] and [`abilities`].

mod abilities;
mod blocklist;
mod catalog;
pub(crate) mod document;
pub(crate) mod handlers;
mod images;
mod keys;
mod license;
mod notes;
mod package;
mod preview;
#[cfg(test)]
mod real_tests;
mod reports;
mod saved;
mod sentences;
mod server;
mod social;
mod status;
mod text;
mod wire;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_platform::Paths;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

#[allow(unused_imports, reason = "installing and updating uses them")]
pub(crate) use self::abilities::{Whys, abilities};
use self::blocklist::BlocklistState;
#[allow(unused_imports, reason = "installing and updating uses them")]
pub(crate) use self::document::{License, PackageDocument};
pub(crate) use self::images::avatar_publisher;
#[allow(unused_imports, reason = "installing and updating uses it")]
pub(crate) use self::package::StorePackage;
use self::reports::ReportsState;
use self::status::StatusState;
pub(crate) use self::text::{is_hidden, plugin_name};
pub(crate) use self::wire::publisher_link;
use crate::auth::{Auth, SigningKeys};
use crate::daemon::Daemon;
use crate::events::EventBus;

pub(crate) struct AppStore {
    auth: Arc<Auth>,
    events: EventBus,
    /// The keys packages are checked with; empty in a build that can't install from the store.
    keys: SigningKeys,
    /// `<data>/store`: the status, the blocklist, reports not sent yet, licenses.
    data_dir: PathBuf,
    /// `<cache>/store`: images.
    cache_dir: PathBuf,
    status: Mutex<StatusState>,
    /// `store.status`'s `open` as it changes, for what follows it in the daemon.
    open: watch::Sender<bool>,
    blocklist: BlocklistState,
    reports: ReportsState,
}

impl std::fmt::Debug for AppStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AppStore").finish_non_exhaustive()
    }
}

impl AppStore {
    pub(crate) fn new(auth: Arc<Auth>, events: EventBus, paths: &Paths) -> Arc<Self> {
        let data_dir = paths.data_dir().join("store");
        let keys = keys::store_keys();
        if keys.is_empty() {
            tracing::info!(
                "this build has no store keys: plugins can't be installed from the store"
            );
        }
        Arc::new(Self {
            blocklist: BlocklistState::load(&data_dir, auth.server_keys()),
            status: Mutex::new(StatusState::load(&data_dir)),
            open: watch::Sender::new(false),
            reports: ReportsState::load(&data_dir),
            keys,
            auth,
            events,
            cache_dir: paths.cache_dir().join("store"),
            data_dir,
        })
    }

    /// Whether this build can check the store's packages, and so install from the store.
    pub(crate) fn installable(&self) -> bool {
        !self.keys.is_empty()
    }

    fn status_state(&self) -> MutexGuard<'_, StatusState> {
        self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Keeps the store's status and blocklist current and sends the install reports kept for later,
/// until the daemon stops: at start, after each sign-in and every half hour.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let store = Arc::clone(&daemon.app_store);
    store.publish_status();
    let Some(mut changes) = daemon.auth.watch_changes() else {
        return;
    };
    let shutdown = daemon.shutdown.clone();
    tokio::spawn(reports::follow(Arc::clone(&store), shutdown.clone()));
    tokio::spawn(async move {
        let mut person = store.auth.signed_in_user();
        let mut next = Instant::now();
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep_until(next) => {
                    next = Instant::now() + blocklist::EVERY;
                    if !refresh(&store, &shutdown).await {
                        return;
                    }
                }
                changed = changes.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let now = store.auth.signed_in_user();
                    if now != person {
                        store.forget_unnamed();
                        if now.is_some() {
                            next = Instant::now();
                        }
                        person = now;
                    }
                    store.publish_status();
                }
            }
        }
    });
}

/// Asks for the status and the blocklist; `false` once the daemon stops.
async fn refresh(store: &AppStore, shutdown: &CancellationToken) -> bool {
    tokio::select! {
        () = shutdown.cancelled() => false,
        () = async {
            store.refresh_status().await;
            store.refresh_blocklist().await;
            store.reports.wake();
        } => true,
    }
}
