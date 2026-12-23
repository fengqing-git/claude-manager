//! The installer itself: the list of what is installed and the releases read from disk, one
//! change at a time for each plugin, and what the app hears of every change.

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_model::Language;
use cm_proto::{ApiError, ErrorCode, Event, PluginBlock, PluginLogLevel, PluginLogLine};
use jiff::Timestamp;
use tokio::sync::{Notify, OwnedMutexGuard, watch};
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

use super::checks::Here;
use super::layout::Layout;
use super::loaded::Loaded;
use super::ports::{Compiler, Runner, Sandboxes, Store};
use super::progress::Progress;
use super::state::{Record, State};
use super::waiting::Wait;
use crate::events::EventBus;

/// The most notes the installer keeps for each plugin's log.
const MAX_NOTES: usize = 100;

pub(crate) struct Setup {
    pub(crate) data_dir: PathBuf,
    pub(crate) store: Arc<dyn Store>,
    pub(crate) runner: Arc<dyn Runner>,
    pub(crate) compiler: Arc<dyn Compiler>,
    pub(crate) sandboxes: Arc<dyn Sandboxes>,
    pub(crate) events: EventBus,
    /// The app's language now.
    pub(crate) language: Box<dyn Fn() -> Language + Send + Sync>,
    /// Someone is signed in as the installer starts: plugins run only while someone is.
    pub(crate) signed_in: bool,
    pub(crate) here: Here,
    pub(crate) timing: Timing,
    pub(crate) clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    /// How long a release just switched to is watched.
    pub(crate) trial: Duration,
    /// Failures in a row within `trial` that send it back to the release before.
    pub(crate) trial_failures: u32,
    /// How often the store is asked for newer releases.
    pub(crate) update_every: Duration,
    /// The longest an automatic update waits for the conversations its plugin opened.
    pub(crate) longest_wait: Duration,
    /// How often the conversations an update waits for are looked at.
    pub(crate) wait_look: Duration,
    /// How long an update is left alone after a conversation began while it downloaded.
    pub(crate) wait_rest: Duration,
    /// How often removed plugins' data is checked for having been kept long enough.
    pub(crate) purge_every: Duration,
    /// The least time between two `plugin.progress` events of a plugin.
    pub(crate) progress_every: Duration,
}

impl Timing {
    pub(crate) const APP: Self = Self {
        trial: Duration::from_secs(60),
        trial_failures: 3,
        update_every: Duration::from_secs(6 * 60 * 60),
        longest_wait: Duration::from_secs(24 * 60 * 60),
        wait_look: Duration::from_secs(10),
        wait_rest: Duration::from_secs(30 * 60),
        purge_every: Duration::from_secs(60 * 60),
        progress_every: Duration::from_millis(250),
    };
}

pub(crate) struct Installer {
    me: Weak<Installer>,
    pub(super) layout: Layout,
    pub(super) store: Arc<dyn Store>,
    pub(super) runner: Arc<dyn Runner>,
    pub(super) compiler: Arc<dyn Compiler>,
    pub(super) sandboxes: Arc<dyn Sandboxes>,
    pub(super) events: EventBus,
    language: Box<dyn Fn() -> Language + Send + Sync>,
    /// Someone is signed in, so plugins may run (`members.rs`).
    pub(super) signed_in: AtomicBool,
    pub(super) here: Here,
    pub(super) timing: Timing,
    clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
    pub(super) progress: Progress,
    state: Mutex<State>,
    /// Held while the state file is written, so writes land in the order of the changes.
    saving: tokio::sync::Mutex<()>,
    /// The release of each plugin that runs, or would, read and checked.
    loaded: Mutex<HashMap<String, Arc<Loaded>>>,
    /// One change at a time for each plugin, by slug.
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Installs and updates under way, by slug.
    work: Mutex<HashMap<String, CancellationToken>>,
    /// Why a plugin could not be started, by id, until it starts.
    troubles: Mutex<HashMap<String, String>>,
    /// The folders picked for a plugin being installed, by id, from before it starts until its
    /// record holds them: it may open a conversation in one as soon as it runs.
    pub(super) starting_folders: Mutex<HashMap<String, Vec<String>>>,
    /// The installer's own lines for each plugin's log, by id.
    notes: Mutex<HashMap<String, VecDeque<PluginLogLine>>>,
    /// The tasks telling the app of each plugin's process, by id.
    followers: Mutex<HashMap<String, AbortHandle>>,
    /// The plugins whose automatic update waits, and for what, by id (`waiting.rs`).
    pub(super) held: Mutex<HashMap<String, Wait>>,
    /// Told when an update begins to wait.
    pub(super) held_anew: Notify,
    /// Set once the start's repairs are done.
    ready: watch::Sender<bool>,
    /// Developer mode is on, for its person: plugins loaded from folders may run.
    folders_allowed: AtomicBool,
}

impl std::fmt::Debug for Installer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Installer").finish_non_exhaustive()
    }
}

/// An install or update under way; dropping it lets the next one of its plugin begin and tells
/// the app's windows it is over, however it ended.
pub(super) struct Work<'a> {
    installer: &'a Installer,
    slug: String,
    pub(super) cancel: CancellationToken,
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        guard(&self.installer.work).remove(&self.slug);
        self.installer.progress.forget(&self.slug);
        self.installer.changed();
    }
}

impl Installer {
    pub(crate) fn new(setup: Setup) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            layout: Layout::new(&setup.data_dir),
            store: setup.store,
            runner: setup.runner,
            compiler: setup.compiler,
            sandboxes: setup.sandboxes,
            events: setup.events,
            language: setup.language,
            signed_in: AtomicBool::new(setup.signed_in),
            here: setup.here,
            timing: setup.timing,
            clock: setup.clock,
            progress: Progress::new(setup.timing.progress_every),
            state: Mutex::new(State::default()),
            saving: tokio::sync::Mutex::new(()),
            loaded: Mutex::new(HashMap::new()),
            locks: Mutex::new(HashMap::new()),
            work: Mutex::new(HashMap::new()),
            troubles: Mutex::new(HashMap::new()),
            starting_folders: Mutex::new(HashMap::new()),
            notes: Mutex::new(HashMap::new()),
            followers: Mutex::new(HashMap::new()),
            held: Mutex::new(HashMap::new()),
            held_anew: Notify::new(),
            ready: watch::Sender::new(false),
            folders_allowed: AtomicBool::new(false),
        })
    }

    /// The installer, for tasks that outlive a call.
    pub(super) fn me(&self) -> Option<Arc<Self>> {
        self.me.upgrade()
    }

    /// The installer, for tasks that end with it.
    pub(super) fn weak(&self) -> Weak<Self> {
        self.me.clone()
    }

    pub(super) fn set_folders_allowed(&self, allowed: bool) {
        self.folders_allowed.store(allowed, Ordering::SeqCst);
    }

    pub(super) fn set_ready(&self) {
        self.ready.send_replace(true);
    }

    /// Waits for the start's repairs.
    pub(crate) async fn wait_ready(&self) {
        let mut ready = self.ready.subscribe();
        let _ = ready.wait_for(|ready| *ready).await;
    }

    pub(super) fn replace_follower(&self, id: &str, follower: AbortHandle) {
        if let Some(before) = guard(&self.followers).insert(id.to_owned(), follower) {
            before.abort();
        }
    }

    pub(crate) fn folders_allowed(&self) -> bool {
        self.folders_allowed.load(Ordering::SeqCst)
    }

    /// Whether where it came from lets it run: a plugin loaded from a folder only while
    /// developer mode is on. Nothing runs while nobody is signed in either (`may_run`).
    pub(super) fn source_allows(&self, record: &Record) -> bool {
        record.dev.is_none() || self.folders_allowed()
    }

    /// What the store's blocklist says of `version` of `record`: a store plugin by its id, one
    /// loaded from a folder by its manifest's slug.
    pub(super) fn block_of(&self, record: &Record, version: &str) -> Option<PluginBlock> {
        match &record.dev {
            None => self.store.blocked(&record.id, version),
            Some(dev) => self.store.blocked_slug(&dev.slug, version),
        }
    }

    pub(super) fn now(&self) -> Timestamp {
        (self.clock)()
    }

    pub(super) fn language(&self) -> Language {
        (self.language)()
    }

    /// Plugins run only while someone is signed in.
    pub(super) fn may_run(&self) -> bool {
        self.signed_in.load(Ordering::SeqCst)
    }

    /// Waits for the change of `slug` under way, if any, to end.
    pub(super) async fn lock(&self, slug: &str) -> OwnedMutexGuard<()> {
        let lock = Arc::clone(guard(&self.locks).entry(slug.to_owned()).or_default());
        lock.lock_owned().await
    }

    /// The change lock of `slug`, unless a change holds it.
    pub(super) fn try_lock(&self, slug: &str) -> Option<OwnedMutexGuard<()>> {
        let lock = Arc::clone(guard(&self.locks).entry(slug.to_owned()).or_default());
        lock.try_lock_owned().ok()
    }

    /// Notes an install or update of `slug` beginning; one at a time.
    pub(super) fn begin(&self, slug: &str) -> Result<Work<'_>, ApiError> {
        let mut work = guard(&self.work);
        if work.contains_key(slug) {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "the plugin is already being installed or updated",
            ));
        }
        let cancel = CancellationToken::new();
        work.insert(slug.to_owned(), cancel.clone());
        Ok(Work {
            installer: self,
            slug: slug.to_owned(),
            cancel,
        })
    }

    /// As [`Self::begin`], once the install or update of `slug` under way, if any, has ended;
    /// cancelled with it.
    pub(super) async fn begin_after(&self, slug: &str) -> Result<Work<'_>, ApiError> {
        loop {
            let under_way = match self.begin(slug) {
                Ok(work) => return Ok(work),
                Err(_) => guard(&self.work).get(slug).cloned(),
            };
            // What is under way holds the lock until it ends.
            drop(self.lock(slug).await);
            if under_way.is_some_and(|cancel| cancel.is_cancelled()) {
                return Err(cancelled());
            }
        }
    }

    /// Stops the install or update of `slug` under way; without one nothing happens.
    pub(crate) fn cancel(&self, slug: &str) {
        if let Some(cancel) = guard(&self.work).get(slug) {
            cancel.cancel();
        }
    }

    pub(super) fn is_working(&self, slug: &str) -> bool {
        guard(&self.work).contains_key(slug)
    }

    pub(super) fn read<T>(&self, look: impl FnOnce(&State) -> T) -> T {
        look(&guard(&self.state))
    }

    /// Changes the state and writes it down before answering.
    pub(super) async fn change<T>(
        &self,
        apply: impl FnOnce(&mut State) -> T,
    ) -> Result<T, ApiError> {
        let _saving = self.saving.lock().await;
        let (value, snapshot) = {
            let mut state = guard(&self.state);
            let value = apply(&mut state);
            (value, state.clone())
        };
        let path = self.layout.state_file();
        let saved = tokio::task::spawn_blocking(move || snapshot.save(&path))
            .await
            .map_err(|_| ApiError::internal("saving the installed plugins stopped"))?;
        if let Err(error) = saved {
            tracing::error!(%error, "could not save the installed plugins");
            return Err(ApiError::internal("could not save the installed plugins"));
        }
        Ok(value)
    }

    /// Takes the state read at a start.
    pub(super) fn replace_state(&self, state: State) {
        *guard(&self.state) = state;
    }

    pub(super) fn loaded(&self, id: &str) -> Option<Arc<Loaded>> {
        guard(&self.loaded).get(id).cloned()
    }

    pub(super) fn set_loaded(&self, id: &str, loaded: Option<Arc<Loaded>>) {
        let mut all = guard(&self.loaded);
        match loaded {
            Some(loaded) => all.insert(id.to_owned(), loaded),
            None => all.remove(id),
        };
    }

    pub(super) fn trouble(&self, id: &str) -> Option<String> {
        guard(&self.troubles).get(id).cloned()
    }

    pub(super) fn set_trouble(&self, id: &str, trouble: Option<String>) {
        let mut all = guard(&self.troubles);
        match trouble {
            Some(trouble) => all.insert(id.to_owned(), trouble),
            None => all.remove(id),
        };
    }

    /// Adds a line to the plugin's log, and to the daemon's.
    pub(super) fn note(&self, id: &str, level: PluginLogLevel, message: impl Into<String>) {
        let message = message.into();
        match level {
            PluginLogLevel::Error | PluginLogLevel::Warn => {
                tracing::warn!(plugin = id, "{message}")
            }
            PluginLogLevel::Info | PluginLogLevel::Debug => {
                tracing::info!(plugin = id, "{message}")
            }
        }
        let line = PluginLogLine {
            at: self.now(),
            level,
            message,
        };
        let mut notes = guard(&self.notes);
        let lines = notes.entry(id.to_owned()).or_default();
        if lines.len() == MAX_NOTES {
            lines.pop_front();
        }
        lines.push_back(line);
    }

    pub(super) fn notes(&self, id: &str) -> Vec<PluginLogLine> {
        guard(&self.notes)
            .get(id)
            .map(|lines| lines.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub(super) fn forget(&self, id: &str) {
        self.set_loaded(id, None);
        self.set_trouble(id, None);
        if let Some(follower) = guard(&self.followers).remove(id) {
            follower.abort();
        }
    }

    /// Tells the app's windows.
    pub(super) fn changed(&self) {
        let view = self.view();
        self.events.publish(Event::PluginsChanged(Box::new(view)));
    }
}

pub(super) fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn cancelled() -> ApiError {
    ApiError::new(ErrorCode::Cancelled, "the install or update was cancelled")
}

pub(super) fn start_failed(reason: &str) -> ApiError {
    ApiError::new(ErrorCode::PluginStartFailed, "the plugin did not start")
        .with_param("reason", reason)
}

pub(super) fn not_installed(plugin: &str) -> ApiError {
    ApiError::not_found("plugin", plugin)
}

/// What an I/O error on the installer's own folders means to the caller.
pub(super) fn io_failed(what: &str, error: &std::io::Error) -> ApiError {
    tracing::error!(%error, "{what}");
    ApiError::internal(what)
}
