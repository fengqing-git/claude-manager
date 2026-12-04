#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows, test))]
mod broker;
pub(crate) mod claude_extension;
mod control;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows, test))]
pub(crate) mod core_check;
pub(crate) mod devtools;
mod encryption;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows, test))]
mod exit_report;
mod follow;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows, test))]
mod journals;
mod linux_stops;
pub(crate) mod local_services;
pub(crate) mod location;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows, test))]
mod memory_guard;
#[cfg(any(all(target_os = "macos", target_arch = "aarch64"), windows, test))]
mod memory_watch;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod native;
#[cfg(windows)]
mod native_windows;
#[cfg(any(windows, test))]
mod profile_check;
#[cfg(any(windows, test))]
mod profile_check_report;
mod regional;
#[cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]
pub(crate) mod rekey;
mod runtime;
mod url;
pub(crate) use follow::follow;
pub(crate) use linux_stops::close_after_linux_stops;
pub(crate) use url::validate as validate_url;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use cm_model::{Instance, InstanceId};
use cm_netstack::NetStack;
use cm_platform::Paths;
use cm_proto::{
    ApiError, BrowserState, BrowserStatus, BrowserUnavailableReason, Event, Notice, NoticeCode,
};
use cm_store::BrowserIdentity;
use tokio::sync::{Mutex, RwLock, mpsc};

use self::runtime::{Launch, Native, Runtime, Session};
use crate::events::EventBus;

struct Entry {
    status: BrowserStatus,
    session: Option<Box<dyn Session>>,
    counted: bool,
}

/// Why the daemon closes an account browser; the log says it, so a closed window can be
/// told apart from a crash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseCause {
    /// The app or a browser tool asked (`browser.close`).
    Requested,
    /// The account is being stopped.
    AccountStopped,
    /// The account is being deleted.
    AccountDeleted,
    /// The account's proxy or environment setting changed.
    SettingsChanged,
    /// The account may no longer run: nobody is signed in, or it is a restricted seat copy.
    AccessEnded,
    /// The account's Linux stopped.
    LinuxStopped,
    /// The account's proxy route changed, and its browser must not outlive the old one.
    ProxyChanged,
    /// The accounts' browser became Google Chrome in their Linux (`crate::guest_browser`).
    GuestBrowser,
    /// Every browser closes: the daemon is quitting or resetting.
    All,
}

impl CloseCause {
    fn name(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::AccountStopped => "account_stopped",
            Self::AccountDeleted => "account_deleted",
            Self::SettingsChanged => "settings_changed",
            Self::AccessEnded => "access_ended",
            Self::LinuxStopped => "linux_stopped",
            Self::ProxyChanged => "proxy_changed",
            Self::GuestBrowser => "guest_browser",
            Self::All => "closing_all",
        }
    }
}

/// Whether Google Chrome in each account's Linux is its only browser (the team browser), so
/// that this computer starts none of its own and keeps nothing of one up (`docs/browser.md`).
/// Browser data from before stays where it is, for when the switch is turned off again.
pub(crate) fn is_off(daemon: &crate::daemon::Daemon) -> bool {
    daemon.guest_browser.is_active()
}

/// The installed browser core checked afresh, for a feedback report: `ok`, or which rule failed
/// and at which path inside the core.
pub(crate) async fn core_summary() -> serde_json::Value {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    return native::core_summary().await;
    #[cfg(windows)]
    return native_windows::core_summary().await;
    #[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), windows)))]
    serde_json::json!({"status": "unsupported"})
}

pub(crate) struct Browsers {
    daemon: OnceLock<Weak<crate::daemon::Daemon>>,
    paths: Paths,
    events: EventBus,
    runtime: Arc<dyn Runtime>,
    entries: RwLock<HashMap<InstanceId, Arc<Mutex<Entry>>>>,
    lifecycle: RwLock<bool>,
    active: AtomicUsize,
}

pub(crate) struct OpenPermit<'a> {
    browsers: &'a Browsers,
    _lifecycle: tokio::sync::RwLockReadGuard<'a, bool>,
}

impl OpenPermit<'_> {
    pub(crate) async fn open(
        self,
        instance: Instance,
        identity: BrowserIdentity,
        network: Arc<NetStack>,
        page: Option<&str>,
        location: Option<location::BrowserLocation>,
    ) -> Result<BrowserStatus, ApiError> {
        self.browsers
            .open_inner(instance, identity, network, page, location, false)
            .await
    }

    pub(crate) async fn ensure(
        self,
        instance: Instance,
        identity: BrowserIdentity,
        network: Arc<NetStack>,
        location: Option<location::BrowserLocation>,
    ) -> Result<BrowserStatus, ApiError> {
        self.browsers
            .open_inner(instance, identity, network, None, location, true)
            .await
    }
}

impl Drop for OpenPermit<'_> {
    fn drop(&mut self) {
        self.browsers.active.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Browsers {
    pub(crate) fn new(paths: Paths, events: EventBus) -> Self {
        Self {
            daemon: OnceLock::new(),
            paths,
            events,
            runtime: Arc::new(Native),
            entries: RwLock::default(),
            lifecycle: RwLock::new(false),
            active: AtomicUsize::new(0),
        }
    }

    pub(crate) fn bind_daemon(&self, daemon: Weak<crate::daemon::Daemon>) {
        let _ = self.daemon.set(daemon);
    }

    async fn entry(&self, id: InstanceId) -> Arc<Mutex<Entry>> {
        self.entries
            .write()
            .await
            .entry(id)
            .or_insert_with(|| {
                Arc::new(Mutex::new(Entry {
                    status: BrowserStatus::stopped(id),
                    session: None,
                    counted: false,
                }))
            })
            .clone()
    }

    pub(crate) fn is_busy(&self) -> bool {
        self.active.load(Ordering::SeqCst) != 0
    }

    pub(crate) async fn begin_open(&self) -> Result<OpenPermit<'_>, ApiError> {
        let lifecycle = self.lifecycle.read().await;
        if *lifecycle {
            return Err(ApiError::disconnected());
        }
        self.active.fetch_add(1, Ordering::SeqCst);
        Ok(OpenPermit {
            browsers: self,
            _lifecycle: lifecycle,
        })
    }

    pub(crate) async fn is_active(&self, id: InstanceId) -> bool {
        self.entry(id).await.lock().await.counted
    }

    pub(crate) async fn admission(&self, id: InstanceId) -> Option<BrowserStatus> {
        match self.runtime.availability().await {
            Ok(()) => None,
            Err(reason) => Some(self.blocked(id, reason).await),
        }
    }

    pub(crate) async fn status(&self, id: InstanceId) -> BrowserStatus {
        let entry = self.entry(id).await;
        let mut entry = entry.lock().await;
        self.refresh_entry(&mut entry).await;
        entry.status.clone()
    }

    pub(crate) async fn devtools(&self, id: InstanceId) -> std::io::Result<devtools::Connection> {
        let hub = self
            .entry(id)
            .await
            .lock()
            .await
            .session
            .as_ref()
            .filter(|session| session.alive())
            .and_then(|session| session.devtools())
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "this account browser does not provide private DevTools",
                )
            })?;
        hub.connect().await
    }

    pub(crate) async fn refresh(&self) {
        let entries: Vec<_> = self.entries.read().await.values().cloned().collect();
        for entry in entries {
            if let Ok(mut entry) = entry.try_lock() {
                self.refresh_entry(&mut entry).await;
            }
        }
    }

    async fn refresh_entry(&self, entry: &mut Entry) {
        if entry
            .session
            .as_ref()
            .is_some_and(|session| !session.alive())
        {
            let reason = entry
                .session
                .as_ref()
                .and_then(|session| session.closed_reason());
            if let Some(session) = entry.session.as_mut()
                && let Err(error) = session.close().await
            {
                let mut status = entry.status.clone();
                status.state = BrowserState::Failed;
                status.error = Some(error);
                self.publish(entry, status);
                return;
            }
            entry.session = None;
            let mut stopped = BrowserStatus::stopped(entry.status.instance);
            stopped.error = reason;
            self.publish(entry, stopped);
        }
    }

    /// Publishes a session's memory notices until its memory watch ends.
    fn forward_notices(&self, id: InstanceId, mut notices: mpsc::Receiver<NoticeCode>) {
        let events = self.events.clone();
        tokio::spawn(async move {
            while let Some(code) = notices.recv().await {
                events.publish(Event::Notice(Notice::new(code, Some(id))));
            }
        });
    }

    #[cfg(test)]
    pub(crate) async fn open(
        &self,
        instance: Instance,
        identity: BrowserIdentity,
        network: Arc<NetStack>,
        page: Option<&str>,
        location: Option<location::BrowserLocation>,
    ) -> Result<BrowserStatus, ApiError> {
        self.begin_open()
            .await?
            .open(instance, identity, network, page, location)
            .await
    }

    async fn open_inner(
        &self,
        instance: Instance,
        identity: BrowserIdentity,
        network: Arc<NetStack>,
        page: Option<&str>,
        location: Option<location::BrowserLocation>,
        reuse_existing: bool,
    ) -> Result<BrowserStatus, ApiError> {
        // The account's browser is in its Linux (`crate::guest_browser`): this computer never
        // starts one for it, whoever asks.
        if self
            .daemon
            .get()
            .and_then(Weak::upgrade)
            .is_some_and(|daemon| is_off(&daemon))
        {
            return Err(ApiError::invalid_request(
                "this account's browser is Google Chrome in its Linux",
            ));
        }
        // Without a requested page the browser starts blank and an open window
        // is left as it is.
        let requested = match page {
            Some(page) if !reuse_existing => Some(url::validate(page)?),
            _ => None,
        };
        let id = instance.id;
        let entry = self.entry(id).await;
        let mut entry = entry.lock().await;
        let may_reuse = entry.status.state == BrowserState::Running && network.has_proxy();
        if let Some(session) = entry.session.as_mut() {
            if session.alive() && may_reuse {
                let Some(url) = requested else {
                    return Ok(entry.status.clone());
                };
                if let Err(error) = session.open(url).await {
                    let mut status = entry.status.clone();
                    status.state = BrowserState::Failed;
                    status.error = Some(error.clone());
                    self.publish(&mut entry, status);
                    return Err(error);
                }
                return Ok(entry.status.clone());
            }
            if session.alive() {
                tracing::info!(account = %id, "closing the account browser to start it again");
            }
            session.close().await?;
            entry.session = None;
        }
        if !network.has_proxy() {
            return Ok(self.block(&mut entry, BrowserUnavailableReason::ProxyUnavailable));
        }
        if let Err(reason) = self.runtime.availability().await {
            return Ok(self.block(&mut entry, reason));
        }
        let encryption_key = self
            .encryption_key(identity.encryption_version, identity.encryption_key_id)
            .await?;
        let mut starting = BrowserStatus::stopped(id);
        starting.state = BrowserState::Starting;
        starting.fingerprint_version = identity.algorithm_version;
        self.publish(&mut entry, starting);
        let profile = self.paths.instance_dir(id).join("browser");
        let local = self
            .daemon
            .get()
            .and_then(Weak::upgrade)
            .and_then(|daemon| {
                daemon
                    .instances
                    .get(id)
                    .map(|guest| local_services::LocalLaunch {
                        service: Arc::clone(&daemon.local_services),
                        guest,
                    })
            });
        // Our own pages in the browser (the LAN notice) speak the app's language, not the
        // account's regional one.
        let ui_language = self
            .daemon
            .get()
            .and_then(Weak::upgrade)
            .map(|daemon| daemon.language());
        let launch = Launch {
            local,
            instance,
            profile,
            identity,
            encryption_key,
            url: requested.unwrap_or_else(url::blank),
            network,
            location,
            ui_language,
        };
        match self.runtime.launch(launch).await {
            Ok(mut session) => {
                if let Some(notices) = session.take_memory_notices() {
                    self.forward_notices(id, notices);
                }
                entry.session = Some(session);
                let mut status = entry.status.clone();
                status.state = BrowserState::Running;
                self.publish(&mut entry, status);
            }
            Err(failure) => {
                entry.session = failure.retained;
                if entry.session.is_some() {
                    let mut status = entry.status.clone();
                    status.state = BrowserState::Failed;
                    status.unavailable = Some(failure.reason);
                    status.error = Some(ApiError::internal(
                        "browser startup cleanup is still pending",
                    ));
                    self.publish(&mut entry, status);
                } else {
                    self.block(&mut entry, failure.reason);
                }
            }
        }
        Ok(entry.status.clone())
    }

    pub(crate) async fn blocked(
        &self,
        id: InstanceId,
        reason: BrowserUnavailableReason,
    ) -> BrowserStatus {
        let entry = self.entry(id).await;
        let mut entry = entry.lock().await;
        if let Some(session) = entry.session.as_mut() {
            tracing::info!(account = %id, ?reason, "closing the account browser: it is unavailable now");
            if let Err(error) = session.close().await {
                let mut status = entry.status.clone();
                status.state = BrowserState::Failed;
                status.error = Some(error);
                self.publish(&mut entry, status);
                return entry.status.clone();
            }
            entry.session = None;
        }
        self.block(&mut entry, reason)
    }

    fn block(&self, entry: &mut Entry, reason: BrowserUnavailableReason) -> BrowserStatus {
        let mut status = BrowserStatus::stopped(entry.status.instance);
        status.state = BrowserState::Blocked;
        status.unavailable = Some(reason);
        self.publish(entry, status);
        entry.status.clone()
    }

    pub(crate) async fn close(
        &self,
        id: InstanceId,
        cause: CloseCause,
    ) -> Result<BrowserStatus, ApiError> {
        let entry = self.entry(id).await;
        let mut entry = entry.lock().await;
        if entry.session.is_some() {
            tracing::info!(account = %id, cause = cause.name(), "closing the account browser");
            let mut stopping = entry.status.clone();
            stopping.state = BrowserState::Stopping;
            self.publish(&mut entry, stopping);
            if let Some(session) = entry.session.as_mut()
                && let Err(error) = session.close().await
            {
                let mut status = entry.status.clone();
                status.state = BrowserState::Failed;
                status.error = Some(error.clone());
                self.publish(&mut entry, status);
                return Err(error);
            }
            entry.session = None;
        }
        self.publish(&mut entry, BrowserStatus::stopped(id));
        Ok(entry.status.clone())
    }

    pub(crate) async fn remove(&self, id: InstanceId) -> Result<(), ApiError> {
        self.close(id, CloseCause::AccountDeleted).await?;
        self.entries.write().await.remove(&id);
        Ok(())
    }

    pub(crate) async fn close_all(&self) -> Result<(), ApiError> {
        let ids: Vec<_> = self.entries.read().await.keys().copied().collect();
        let mut failure = None;
        for id in ids {
            if let Err(error) = self.close(id, CloseCause::All).await {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    pub(crate) async fn pause(&self) -> tokio::sync::RwLockWriteGuard<'_, bool> {
        self.lifecycle.write().await
    }

    pub(crate) async fn shutdown(&self) -> Result<(), ApiError> {
        *self.lifecycle.write().await = true;
        self.close_all().await
    }

    fn publish(&self, entry: &mut Entry, status: BrowserStatus) {
        let active = entry.session.is_some() || status.state == BrowserState::Starting;
        if active != entry.counted {
            if active {
                self.active.fetch_add(1, Ordering::SeqCst);
            } else {
                self.active.fetch_sub(1, Ordering::SeqCst);
            }
            entry.counted = active;
        }
        if entry.status != status {
            self.events.publish(Event::BrowserStatus(status.clone()));
            entry.status = status;
        }
    }
}
