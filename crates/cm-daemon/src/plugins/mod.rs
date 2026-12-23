//! Plugins (`docs/plugins.md`): their programs, kept running; the channel to each
//! (`cm-plugin-channel`); and the gate every call of theirs passes before it reaches the daemon.
//! Installing decides what runs, with what grant ([`Plugins::start`]); this module only runs it.

#![allow(
    dead_code,
    reason = "installing and account plugins start plugins and call their exports; until then only tests do"
)]

pub(crate) mod account;
mod address;
mod backend_token;
mod calls;
mod channel;
mod checks;
pub(crate) mod dev;
mod errors;
mod events;
mod gate;
pub(crate) mod grant;
pub(crate) mod grants;
mod host;
mod http;
pub(crate) mod install;
mod log;
mod news;
mod official;
mod process;
mod rate;
mod registry;
pub(crate) mod said;
mod services;
mod signed_file;
mod storage;
mod supervisor;
pub(crate) mod ui;
mod usage;
pub(crate) mod windows;

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_platform::ProcessIdentity;
use cm_plugin_channel::exports::{
    LIFECYCLE_START, LIFECYCLE_STOP, TOOLS_CALL, UI_MESSAGES_ON_MESSAGE,
};
use cm_plugin_channel::{ExportError, LogLevel, PluginKind};
use cm_proto::PluginGrantEnd;
use jiff::Timestamp;
use serde_json::Value;
use thiserror::Error;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use self::channel::Channel;
use self::checks::Shared;
pub(crate) use self::grant::{Grant, Tier};
use self::grants::Grants;
use self::host::{DaemonHost, Host};
use self::log::Log;
pub(crate) use self::log::LogEntry;
use self::official::Official;
use self::process::{Launch, Programs};
pub(crate) use self::signed_file::SignedFile;
use self::usage::{Kept, Meter, SystemMeter, Usage};
use self::windows::{DaemonAround, FloatingPage, Windows};
use crate::daemon::Daemon;

/// What runs, from what was installed.
#[derive(Debug, Clone)]
pub(crate) struct PluginSpec {
    /// The plugin's id in the store.
    pub(crate) id: String,
    /// The name its hello says.
    pub(crate) slug: String,
    /// As its manifest names it: what the app shows its notifications under.
    pub(crate) name: String,
    /// Its manifest's names by language, which stand in for `name` in theirs.
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) version: String,
    pub(crate) program: Program,
    pub(crate) grant: Grant,
    /// Its own folder, `plugins/<id>/data/`: `storage` reads and writes only in it.
    pub(crate) data: PathBuf,
    /// The pages its manifest declares (`ui.placements[].id`).
    pub(crate) pages: Vec<String>,
    /// Those of them that float, when it may have any.
    pub(crate) floating: Vec<FloatingPage>,
    /// An account-level plugin's skills, commands and agents ([`account::load`]), which the
    /// accounts it is attached to get with its tools.
    pub(crate) account_text: Option<Arc<account::AccountText>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Program {
    /// A precompiled component, which `cm-plugin-host` runs.
    Wasm { component: PathBuf },
    /// A program of its own, which runs without the plugin host: the file the store signed, or
    /// it does not start.
    Native {
        executable: PathBuf,
        signed: SignedFile,
    },
}

impl Program {
    fn kind(&self) -> PluginKind {
        match self {
            Self::Wasm { .. } => PluginKind::Wasm,
            Self::Native { .. } => PluginKind::Native,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PluginState {
    Starting,
    Running {
        pid: Option<u32>,
    },
    /// Failed, and starts again at `retry_at`.
    Waiting {
        reason: String,
        retry_at: Timestamp,
    },
    /// Failed too often in a row, or its program is not the file the store signed; it stays
    /// stopped until started again.
    Failed {
        reason: String,
    },
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PluginStatus {
    pub(crate) id: String,
    pub(crate) slug: String,
    pub(crate) version: String,
    pub(crate) state: PluginState,
    /// Failures in a row; forgotten after ten minutes of running.
    pub(crate) failures: u32,
    pub(crate) running_since: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum StartError {
    #[error("this plugin may not run as a program of its own")]
    NativeNotAllowed,
    #[error("{0} is only for official plugins with a program of their own")]
    Reserved(String),
    /// The first start failed; it is tried again after a pause.
    #[error("the plugin did not start: {0}")]
    Failed(String),
    #[error("the plugin was stopped before it started")]
    Stopped,
    #[error("the daemon is not ready to run plugins")]
    NotReady,
}

#[derive(Debug, Clone, Error)]
pub(crate) enum InvokeError {
    #[error("the plugin is not running")]
    NotRunning,
    #[error("the plugin did not answer in time")]
    Timeout,
    #[error("the plugin's channel closed")]
    Closed,
    #[error(transparent)]
    Export(#[from] ExportError),
}

/// How long the daemon waits for an export's reply.
fn time_limit(export: &str) -> Duration {
    match export {
        LIFECYCLE_START => supervisor::START_TIMEOUT,
        LIFECYCLE_STOP => supervisor::STOP_TIMEOUT,
        TOOLS_CALL => Duration::from_secs(120),
        UI_MESSAGES_ON_MESSAGE => Duration::from_secs(30),
        _ => Duration::from_secs(30),
    }
}

/// One plugin the daemon keeps running.
pub(crate) struct Entry {
    spec: PluginSpec,
    status: watch::Sender<PluginStatus>,
    log: Arc<Log>,
    usage: Arc<Usage>,
    /// The process of its program while that runs, when known.
    process: Mutex<Option<ProcessIdentity>>,
    channel: Mutex<Option<Arc<Channel>>>,
    stop: CancellationToken,
    task: Mutex<Option<JoinHandle<()>>>,
    /// What every plugin of the daemon shares.
    shared: Arc<Shared>,
    official: Arc<Official>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Entry {
    fn set_state(&self, state: PluginState, failures: u32) {
        *lock(&self.process) = None;
        self.status.send_modify(|status| {
            status.state = state;
            status.failures = failures;
            status.running_since = None;
        });
    }

    fn set_running(&self, pid: Option<u32>, process: Option<ProcessIdentity>) {
        *lock(&self.process) = process;
        self.status.send_modify(|status| {
            status.state = PluginState::Running { pid };
            status.running_since = Some(Timestamp::now());
        });
    }

    /// Since when its program runs, and its process when known.
    fn running(&self) -> (Option<Timestamp>, Option<ProcessIdentity>) {
        let since = self.status.borrow().running_since;
        let process = since.and_then(|_| lock(&self.process).clone());
        (since, process)
    }

    fn lock_channel(&self) -> MutexGuard<'_, Option<Arc<Channel>>> {
        lock(&self.channel)
    }

    fn offer(&self, account: InstanceId) -> Option<account::Offer> {
        let grant = &self.spec.grant;
        (grant.is_account_level() && grant.may_act_for(account)).then(|| account::Offer {
            id: self.spec.id.clone(),
            slug: self.spec.slug.clone(),
            version: self.spec.version.clone(),
            running_since: self.status.borrow().running_since,
            text: self.spec.account_text.clone(),
        })
    }

    async fn stop(&self) {
        self.stop.cancel();
        let task = lock(&self.task).take();
        if let Some(task) = task {
            let _ = task.await;
        }
    }
}

/// Every plugin the daemon runs, by its id in the store.
pub(crate) struct Plugins {
    host: OnceLock<Arc<dyn Host>>,
    launcher: Arc<dyn Launch>,
    meter: Arc<dyn Meter>,
    entries: Mutex<HashMap<String, Arc<Entry>>>,
    /// The log and usage of each plugin started since the daemon started, until forgotten.
    kept: Mutex<HashMap<String, Kept>>,
    shared: Arc<Shared>,
    /// What stands behind the calls and events of official plugins.
    official: Arc<Official>,
    /// Moves whenever a plugin is started or stopped, so its spec may have changed.
    changes: watch::Sender<u64>,
}

impl std::fmt::Debug for Plugins {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Plugins").finish_non_exhaustive()
    }
}

impl Default for Plugins {
    fn default() -> Self {
        Self {
            host: OnceLock::new(),
            launcher: Arc::new(Programs),
            meter: Arc::new(SystemMeter),
            entries: Mutex::new(HashMap::new()),
            kept: Mutex::new(HashMap::new()),
            shared: Arc::default(),
            official: Arc::default(),
            changes: watch::Sender::new(0),
        }
    }
}

impl Plugins {
    /// Gives plugins their way to the daemon, once it is whole.
    pub(crate) fn attach(&self, daemon: &Arc<Daemon>) {
        let _ = self.host.set(Arc::new(DaemonHost::new(daemon)));
        self.official.grants.attach(daemon);
        let around = Arc::new(DaemonAround::new(daemon));
        self.official.windows.attach(around);
    }

    /// The sessions official plugins may ask the person for.
    pub(crate) fn grants(&self) -> &Arc<Grants> {
        &self.official.grants
    }

    /// The windows the app shows for plugins.
    pub(crate) fn windows(&self) -> &Arc<Windows> {
        &self.official.windows
    }

    /// Whether a conversation the plugin `id` opened is at work.
    pub(crate) fn has_busy_conversation(&self, id: &str) -> bool {
        self.host
            .get()
            .is_some_and(|host| host.has_busy_conversation(id))
    }

    #[cfg(test)]
    fn with(host: Arc<dyn Host>, launcher: Arc<dyn Launch>) -> Self {
        let plugins = Self {
            launcher,
            ..Self::default()
        };
        let _ = plugins.host.set(host);
        plugins
    }

    fn entry(&self, id: &str) -> Option<Arc<Entry>> {
        lock(&self.entries).get(id).cloned()
    }

    /// Runs `spec`, in place of what ran under its id before, and waits for its start. When
    /// that fails, it is still tried again after a pause; stop it to keep it stopped.
    pub(crate) async fn start(&self, spec: PluginSpec) -> Result<(), StartError> {
        if let Program::Native { .. } = spec.program
            && spec.grant.tier() != Tier::Official
        {
            return Err(StartError::NativeNotAllowed);
        }
        let native_official =
            spec.program.kind() == PluginKind::Native && spec.grant.tier() == Tier::Official;
        if let Some(reserved) = spec.grant.reserved().next()
            && !native_official
        {
            return Err(StartError::Reserved(reserved.to_owned()));
        }
        let host = self.host.get().cloned().ok_or(StartError::NotReady)?;
        let is_another = self.entry(&spec.id).is_some_and(|before| {
            (&before.spec.version, &before.spec.program) != (&spec.version, &spec.program)
        });
        let why = if is_another {
            PluginGrantEnd::PluginUpdated
        } else {
            PluginGrantEnd::PluginStopped
        };
        self.stop(&spec.id, why).await;
        let kept = self.keep(&spec.id);
        kept.usage.set_limits(process::limits(&spec));
        let (status, _) = watch::channel(PluginStatus {
            id: spec.id.clone(),
            slug: spec.slug.clone(),
            version: spec.version.clone(),
            state: PluginState::Starting,
            failures: 0,
            running_since: None,
        });
        let entry = Arc::new(Entry {
            spec,
            status,
            log: kept.log,
            usage: kept.usage,
            process: Mutex::new(None),
            channel: Mutex::new(None),
            stop: CancellationToken::new(),
            task: Mutex::new(None),
            shared: Arc::clone(&self.shared),
            official: Arc::clone(&self.official),
        });
        let (first, started) = oneshot::channel();
        let task = tokio::spawn(supervisor::supervise(
            Arc::clone(&entry),
            host,
            Arc::clone(&self.launcher),
            first,
        ));
        *lock(&entry.task) = Some(task);
        if let Some(previous) =
            lock(&self.entries).insert(entry.spec.id.clone(), Arc::clone(&entry))
        {
            // Another start of the same id came in between; it gives way to this one.
            previous.stop.cancel();
        }
        self.changed();
        started.await.unwrap_or(Err(StartError::Stopped))
    }

    /// Stops the plugin and keeps it stopped. The session it may have been granted ends first,
    /// for `why`.
    pub(crate) async fn stop(&self, id: &str, why: PluginGrantEnd) {
        let entry = lock(&self.entries).remove(id);
        if let Some(entry) = entry {
            self.changed();
            // Told to stop before its session ends, it opens no other in between.
            entry.stop.cancel();
            self.official.grants.plugin_stops(id, why);
            entry.stop().await;
        }
    }

    /// Stops every plugin, as the daemon stops.
    pub(crate) async fn stop_all(&self) {
        self.official.grants.close().await;
        let entries: Vec<Arc<Entry>> = lock(&self.entries)
            .drain()
            .map(|(_, entry)| entry)
            .collect();
        self.changed();
        futures::future::join_all(entries.iter().map(|entry| entry.stop())).await;
    }

    pub(crate) fn status(&self, id: &str) -> Option<PluginStatus> {
        self.entry(id).map(|entry| entry.status.borrow().clone())
    }

    pub(crate) fn list(&self) -> Vec<PluginStatus> {
        let mut statuses: Vec<PluginStatus> = lock(&self.entries)
            .values()
            .map(|entry| entry.status.borrow().clone())
            .collect();
        statuses.sort_by(|a, b| a.id.cmp(&b.id));
        statuses
    }

    /// Follows the plugin's status from now on.
    pub(crate) fn watch(&self, id: &str) -> Option<watch::Receiver<PluginStatus>> {
        self.entry(id).map(|entry| entry.status.subscribe())
    }

    /// Calls an export of the running plugin, such as `tools.list`.
    pub(crate) async fn invoke(
        &self,
        id: &str,
        export: &str,
        args: Value,
    ) -> Result<Value, InvokeError> {
        let channel = self
            .entry(id)
            .and_then(|entry| entry.lock_channel().clone())
            .ok_or(InvokeError::NotRunning)?;
        channel.invoke(export, args, time_limit(export)).await
    }

    /// The newest `lines` of the plugin's log, oldest first; kept after it stopped.
    pub(crate) fn log(&self, id: &str, lines: usize) -> Vec<LogEntry> {
        self.kept(id)
            .map(|kept| kept.log.tail(lines))
            .unwrap_or_default()
    }

    /// The pages the running plugin declares.
    pub(crate) fn pages(&self, id: &str) -> Option<Vec<String>> {
        self.entry(id).map(|entry| entry.spec.pages.clone())
    }

    fn changed(&self) {
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    /// Moves whenever a plugin is started or stopped: what [`Plugins::offers`] says may have
    /// changed.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// The account-level plugins attached to `account`, by slug: its conversations get their
    /// tools and text (`account`).
    pub(crate) fn offers(&self, account: InstanceId) -> Vec<account::Offer> {
        let mut offers: Vec<account::Offer> = lock(&self.entries)
            .values()
            .filter_map(|entry| entry.offer(account))
            .collect();
        offers.sort_by(|a, b| a.slug.cmp(&b.slug).then_with(|| a.id.cmp(&b.id)));
        offers
    }

    /// `id`, while it is an account-level plugin attached to `account`.
    pub(crate) fn offer(&self, id: &str, account: InstanceId) -> Option<account::Offer> {
        self.entry(id)?.offer(account)
    }

    /// Adds to the plugin's own log, which its author reads.
    pub(crate) fn write_log(&self, id: &str, level: LogLevel, message: &str) {
        if let Some(kept) = self.kept(id) {
            kept.log.write(level, message);
        }
    }
}

#[cfg(test)]
mod tests;
