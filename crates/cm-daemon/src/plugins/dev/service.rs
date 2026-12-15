//! Developer mode itself: its switch, whose it is and when it goes off by itself, one build at
//! a time, installing what a build made, and the folders it watches.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cm_model::{InstanceId, Language};
use cm_proto::{
    ApiError, DevAccess, DevBuild, DevBuildResult, DevBuildState, DevBuildStep, DevPlugin,
    DevPreview, DevProblem, DevSeverity, DevStatus, DevStepTime, DevTurnedOff, ErrorCode, Event,
    PluginAbilities,
};
use jiff::Timestamp;
use tokio::sync::{OwnedMutexGuard, watch as channel};
use tokio::task::AbortHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::builder::{PackEnd, PackRequest, Packer, problem};
use super::document;
use super::identity::{Developer, Developers, Lookup};
use super::mode::{Known, Mode};
use super::report::{Event as ToolEvent, Outcome};
use super::sdk::{self, Sdk};
use super::verify::Verifier;
use super::watch::{self, Settling};
use crate::app_store;
use crate::events::EventBus;
use crate::plugins::install::{
    FolderOrigin, FolderPackage, FolderPlugin, Installer, developer_mode_off, folder_slug,
    remove_tree,
};

/// The most problems one build keeps.
const MAX_PROBLEMS: usize = 200;
/// The most built packages kept waiting to be installed.
const MAX_READY: usize = 8;
/// How long the store's word on the person stays fresh for `plugin.devStatus`.
const FRESH: Duration = Duration::from_secs(60);

pub(crate) struct Setup {
    pub(crate) data_dir: PathBuf,
    pub(crate) installer: Arc<Installer>,
    pub(crate) developers: Arc<dyn Developers>,
    pub(crate) verifier: Arc<dyn Verifier>,
    pub(crate) packer: Arc<dyn Packer>,
    pub(crate) events: EventBus,
    /// The app's language now.
    pub(crate) language: Box<dyn Fn() -> Language + Send + Sync>,
    pub(crate) timing: Timing,
    pub(crate) clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Timing {
    /// How often a watched folder is looked at.
    pub(crate) look_every: Duration,
    /// How long a folder stays as it is before its change is built.
    pub(crate) quiet: Duration,
    /// How often the store is asked again whether the person is a developer.
    pub(crate) check_every: Duration,
    /// The least time between two `plugin.devChanged` events while a tool writes lines.
    pub(crate) publish_every: Duration,
}

impl Timing {
    pub(crate) const APP: Self = Self {
        look_every: watch::LOOK_EVERY,
        quiet: Duration::from_millis(cm_proto::DEV_RELOAD_QUIET_MS),
        check_every: Duration::from_secs(10 * 60),
        publish_every: Duration::from_millis(200),
    };
}

/// What the store said of the person signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Access {
    SignedOut,
    Checking,
    Unknown,
    NotDeveloper,
    Developer(Developer),
}

/// A package built and checked, waiting for `plugin.devInstall`.
#[derive(Clone)]
struct Ready {
    build: DevBuild,
    package: FolderPackage,
    origin: FolderOrigin,
    /// The folder it was made in, deleted once it is installed or dropped.
    out: PathBuf,
}

struct State {
    mode: Mode,
    access: Access,
    /// The person `access` is about, and when the store was last asked.
    person: Option<String>,
    checked_at: Option<Instant>,
    /// The build under way, or else the last one.
    build: Option<DevBuild>,
    cancel: Option<CancellationToken>,
    /// The plugin being installed, by the slug it runs as.
    installing: Option<String>,
    builds: u64,
    /// By the package's SHA-256.
    ready: HashMap<String, Ready>,
    /// By plugin id: its newest build that did not become what runs.
    last_builds: HashMap<String, DevBuild>,
    /// By plugin id: a build that may do more, waiting for the person.
    waiting: HashMap<String, DevPreview>,
    /// Plugins whose folders changed while another build ran.
    queued: VecDeque<String>,
    /// By plugin id: its folder's fingerprint when its last build started, so a change that
    /// build already had is not built again.
    built_from: HashMap<String, u64>,
    watchers: HashMap<String, AbortHandle>,
    published_at: Option<Instant>,
    publish_later: bool,
}

/// Why a build did not become a package to install.
enum Stop {
    Failed(DevProblem, Option<String>),
    Cancelled,
}

pub(crate) struct DevMode {
    me: Weak<DevMode>,
    installer: Arc<Installer>,
    developers: Arc<dyn Developers>,
    verifier: Arc<dyn Verifier>,
    packer: Arc<dyn Packer>,
    events: EventBus,
    language: Box<dyn Fn() -> Language + Send + Sync>,
    timing: Timing,
    clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
    path: PathBuf,
    builds_dir: PathBuf,
    state: Mutex<State>,
    /// Held while the switch's file is written.
    saving: tokio::sync::Mutex<()>,
    /// Held by the build or install under way: one at a time.
    building: Arc<tokio::sync::Mutex<()>>,
    /// One `plugin.devSetEnabled` at a time.
    switching: tokio::sync::Mutex<()>,
    /// One look at who is signed in at a time.
    checking: tokio::sync::Mutex<()>,
    /// What the store last said of the person, for what follows it (`cm-plugins`).
    access: channel::Sender<DevAccess>,
}

impl std::fmt::Debug for DevMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("DevMode").finish_non_exhaustive()
    }
}

impl DevMode {
    pub(crate) fn new(setup: Setup) -> Arc<Self> {
        let plugins = setup.data_dir.join("plugins");
        let path = plugins.join("developer.json");
        let mode = Mode::load(&path);
        Arc::new_cyclic(|me| Self {
            me: me.clone(),
            installer: setup.installer,
            developers: setup.developers,
            verifier: setup.verifier,
            packer: setup.packer,
            events: setup.events,
            language: setup.language,
            timing: setup.timing,
            clock: setup.clock,
            path,
            builds_dir: plugins.join(".dev-builds"),
            state: Mutex::new(State {
                mode,
                access: Access::Checking,
                person: None,
                checked_at: None,
                build: None,
                cancel: None,
                installing: None,
                builds: 0,
                ready: HashMap::new(),
                last_builds: HashMap::new(),
                waiting: HashMap::new(),
                queued: VecDeque::new(),
                built_from: HashMap::new(),
                watchers: HashMap::new(),
                published_at: None,
                publish_later: false,
            }),
            saving: tokio::sync::Mutex::new(()),
            building: Arc::new(tokio::sync::Mutex::new(())),
            switching: tokio::sync::Mutex::new(()),
            checking: tokio::sync::Mutex::new(()),
            access: channel::Sender::new(DevAccess::Checking),
        })
    }

    /// Clears what builds of an earlier run left, then follows who is signed in until the
    /// daemon stops: developer mode goes off when they sign out, someone else signs in or the
    /// store no longer counts them as a developer.
    pub(crate) async fn follow(self: Arc<Self>) {
        let builds = self.builds_dir.clone();
        let _ = tokio::task::spawn_blocking(move || remove_tree(&builds)).await;
        self.installer.wait_ready().await;
        let mut changes = self.developers.changes();
        loop {
            self.check().await;
            let sleep = tokio::time::sleep(self.timing.check_every);
            let mut closed = false;
            match changes.as_mut() {
                Some(receiver) => tokio::select! {
                    changed = receiver.changed() => closed = changed.is_err(),
                    // The app may have had the store asked since; skipping this turn would double
                    // the wait for the next.
                    () = sleep => self.expire(),
                },
                None => {
                    sleep.await;
                    self.expire();
                }
            }
            if closed {
                changes = None;
            }
        }
    }

    /// Tells the app again whenever its language changes, until `changes` ends: the plugins'
    /// names are in it.
    pub(crate) async fn follow_language<T>(self: Arc<Self>, mut changes: channel::Receiver<T>) {
        let mut shown = (self.language)();
        while changes.changed().await.is_ok() {
            let language = (self.language)();
            if language != shown {
                shown = language;
                self.publish();
            }
        }
    }

    fn read<T>(&self, look: impl FnOnce(&State) -> T) -> T {
        look(&guard(&self.state))
    }

    fn update<T>(&self, apply: impl FnOnce(&mut State) -> T) -> T {
        apply(&mut guard(&self.state))
    }

    fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// Developer mode is on and its plugins may run.
    pub(crate) fn is_on(&self) -> bool {
        self.read(|state| state.mode.enabled) && self.installer.folders_allowed()
    }

    /// What the store says of the person signed in, told again whenever it changes.
    pub(crate) fn access(&self) -> channel::Receiver<DevAccess> {
        self.access.subscribe()
    }

    /// Asks the store about the person now, as when it may have changed its word: an
    /// application decided, or an answer saying they are no developer.
    pub(crate) async fn recheck(&self) {
        self.expire();
        self.check().await;
    }

    /// Has the next check ask the store, however fresh its word on the person is.
    fn expire(&self) {
        self.update(|state| state.checked_at = None);
    }

    fn require_on(&self) -> Result<(), ApiError> {
        if self.is_on() {
            Ok(())
        } else {
            Err(developer_mode_off())
        }
    }

    /// Developer mode on, for `plugin.devLogs` and `plugin.devUsage`.
    pub(crate) fn check_on(&self) -> Result<(), ApiError> {
        self.require_on()
    }

    /// `plugin.devStatus` and the `plugin.devChanged` event.
    pub(crate) fn status(&self) -> DevStatus {
        let plugins = self.installer.folder_plugins();
        self.read(|state| {
            let (access, tier) = match &state.access {
                Access::SignedOut => (DevAccess::SignedOut, None),
                Access::Checking => (DevAccess::Checking, None),
                Access::Unknown => (DevAccess::Unknown, None),
                Access::NotDeveloper => (DevAccess::NotDeveloper, None),
                Access::Developer(developer) if developer.suspended => (DevAccess::Suspended, None),
                Access::Developer(developer) => (DevAccess::Developer, Some(developer.tier)),
            };
            DevStatus {
                access,
                tier,
                enabled: state.mode.enabled,
                turned_off: state.mode.turned_off,
                build: state.build.clone(),
                plugins: plugins
                    .into_iter()
                    .map(|plugin| DevPlugin {
                        last_build: state.last_builds.get(&plugin.id).cloned(),
                        waiting: state.waiting.get(&plugin.id).cloned(),
                        id: plugin.id,
                        slug: plugin.slug,
                        name: plugin.name,
                        folder: shown(&plugin.folder),
                        auto_reload: plugin.auto_reload,
                        version: plugin.version,
                        build: plugin.build,
                        loaded_at: plugin.loaded_at,
                    })
                    .collect(),
            }
        })
    }

    /// Whether the store's word on the person is `max_age` old, or was never heard.
    fn is_stale(&self, max_age: Duration) -> bool {
        self.read(|state| state.checked_at.is_none_or(|at| at.elapsed() >= max_age))
    }

    /// With every `plugin.devStatus`: once the store's word on the person is no longer
    /// [`FRESH`] it is asked again, without waiting; `plugin.devChanged` tells what changed.
    pub(crate) fn refresh_if_stale(&self) {
        if self.is_stale(FRESH)
            && let Some(dev) = self.me.upgrade()
        {
            tokio::spawn(async move { dev.check_older_than(FRESH).await });
        }
    }

    fn publish(&self) {
        self.update(|state| state.published_at = Some(Instant::now()));
        let status = self.status();
        self.access.send_if_modified(|access| {
            let changed = *access != status.access;
            *access = status.access;
            changed
        });
        self.events
            .publish(Event::PluginDevChanged(Box::new(status)));
    }

    /// Publishes a build's progress: at once when `now`, otherwise at most every
    /// `publish_every`, the last change always told.
    fn publish_progress(&self, now: bool) {
        let wait = self.update(|state| {
            let since = state.published_at.map(|at| at.elapsed());
            match since {
                Some(since) if !now && since < self.timing.publish_every => {
                    if state.publish_later {
                        return Some(None);
                    }
                    state.publish_later = true;
                    Some(Some(self.timing.publish_every - since))
                }
                _ => None,
            }
        });
        match wait {
            None => self.publish(),
            Some(None) => {}
            Some(Some(wait)) => {
                let weak = self.me.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(wait).await;
                    if let Some(dev) = weak.upgrade() {
                        dev.update(|state| state.publish_later = false);
                        dev.publish();
                    }
                });
            }
        }
    }

    async fn save(&self, apply: impl FnOnce(&mut Mode)) -> Result<(), ApiError> {
        let _saving = self.saving.lock().await;
        let mode = self.update(|state| {
            apply(&mut state.mode);
            state.mode.clone()
        });
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || mode.save(&path))
            .await
            .map_err(|_| ApiError::internal("saving developer mode stopped"))?
            .map_err(|error| {
                tracing::error!(%error, "could not save developer mode's switch");
                ApiError::internal("could not save developer mode's switch")
            })
    }

    /// Looks at who is signed in and what the store says of them, and turns developer mode off
    /// or lets its plugins run accordingly.
    pub(crate) async fn check(&self) {
        self.check_older_than(self.timing.check_every).await;
    }

    /// [`Self::check`], with the store asked when its word is `max_age` old. Whoever comes
    /// while it is being asked waits, and then finds its word fresh.
    async fn check_older_than(&self, max_age: Duration) {
        let _one = self.checking.lock().await;
        let person = match self.developers.signed_in() {
            None => {
                self.update(|state| {
                    state.access = Access::SignedOut;
                    state.person = None;
                });
                if self.read(|state| state.mode.enabled) {
                    self.turn_off(Some(DevTurnedOff::SignedOut)).await;
                }
                self.publish();
                return;
            }
            Some(None) => {
                self.update(|state| {
                    if state.person.is_none() {
                        state.access = Access::Checking;
                    }
                });
                self.publish();
                return;
            }
            Some(Some(person)) => person,
        };
        let mode = self.read(|state| state.mode.clone());
        if mode.enabled && mode.person.as_deref() != Some(person.as_str()) {
            self.turn_off(Some(DevTurnedOff::OtherPerson)).await;
        }
        let is_new = self.read(|state| state.person.as_deref() != Some(person.as_str()));
        if is_new {
            let known = mode.known_for(&person).map(|known| match &known.developer {
                Some(developer) => Access::Developer(developer.clone()),
                None => Access::NotDeveloper,
            });
            self.update(|state| {
                state.person = Some(person.clone());
                state.access = known.unwrap_or(Access::Checking);
                state.checked_at = None;
            });
            self.publish();
        }
        let access = if is_new || self.is_stale(max_age) {
            self.refresh(&person).await
        } else {
            self.read(|state| state.access.clone())
        };
        self.settle(&person, &access).await;
    }

    /// Asks the store about `person` now; while it can't be asked, its last answer stands.
    async fn refresh(&self, person: &str) -> Access {
        let lookup = self.developers.me().await;
        let access = match lookup {
            Lookup::Developer(developer) => {
                self.remember(person, Some(developer.clone())).await;
                Access::Developer(developer)
            }
            Lookup::NotDeveloper => {
                self.remember(person, None).await;
                Access::NotDeveloper
            }
            Lookup::SignedOut => Access::SignedOut,
            Lookup::Unreachable(reason) => {
                tracing::info!(%reason, "could not ask the store whether the person is a developer");
                let known = self.read(|state| state.mode.known_for(person).cloned());
                match known {
                    Some(Known {
                        developer: Some(developer),
                        ..
                    }) => Access::Developer(developer),
                    Some(Known {
                        developer: None, ..
                    }) => Access::NotDeveloper,
                    None => Access::Unknown,
                }
            }
        };
        let changed = self.update(|state| {
            let changed = state.access != access;
            if state.person.as_deref() == Some(person) {
                state.access = access.clone();
                state.checked_at = Some(Instant::now());
            }
            changed
        });
        if changed {
            self.publish();
        }
        access
    }

    async fn remember(&self, person: &str, developer: Option<Developer>) {
        let known = Known {
            person: person.to_owned(),
            developer,
        };
        if self.read(|state| state.mode.known.as_ref() == Some(&known)) {
            return;
        }
        let _ = self.save(|mode| mode.known = Some(known)).await;
    }

    /// Turns developer mode off when `access` no longer allows it, or lets its plugins run
    /// once it does.
    async fn settle(&self, person: &str, access: &Access) {
        let mode = self.read(|state| state.mode.clone());
        if !mode.enabled || mode.person.as_deref() != Some(person) {
            return;
        }
        match access {
            Access::NotDeveloper => self.turn_off(Some(DevTurnedOff::NotDeveloper)).await,
            Access::Developer(developer) if developer.suspended => {
                self.turn_off(Some(DevTurnedOff::NotDeveloper)).await;
            }
            Access::SignedOut => self.turn_off(Some(DevTurnedOff::SignedOut)).await,
            Access::Developer(_) => {
                if !self.installer.folders_allowed() {
                    self.installer.allow_folders().await;
                    self.watch_all();
                    self.publish();
                }
            }
            Access::Checking | Access::Unknown => {}
        }
    }

    /// `plugin.devSetEnabled`. Turning on needs a developer signed in and the system's
    /// verification of the person; turning off needs nothing.
    pub(crate) async fn set_enabled(&self, enabled: bool) -> Result<DevStatus, ApiError> {
        let _one = self.switching.lock().await;
        if !enabled {
            if self.read(|state| state.mode.enabled) {
                self.turn_off(None).await;
            } else if self.read(|state| state.mode.turned_off.is_some()) {
                self.save(|mode| mode.turned_off = None).await?;
                self.publish();
            }
            return Ok(self.status());
        }
        if self.is_on() {
            return Ok(self.status());
        }
        let person = match self.developers.signed_in() {
            None => return Err(not_developer("signedOut")),
            Some(None) => return Err(not_developer("checking")),
            Some(Some(person)) => person,
        };
        let is_new = self.read(|state| state.person.as_deref() != Some(person.as_str()));
        if is_new {
            self.update(|state| {
                state.person = Some(person.clone());
                state.access = Access::Checking;
            });
        }
        let developer = match self.refresh(&person).await {
            Access::Developer(developer) if !developer.suspended => developer,
            Access::Developer(_) => return Err(not_developer("suspended")),
            Access::NotDeveloper => return Err(not_developer("notDeveloper")),
            Access::SignedOut => return Err(not_developer("signedOut")),
            Access::Checking => return Err(not_developer("checking")),
            Access::Unknown => return Err(not_developer("unknown")),
        };
        self.verifier.verify().await?;
        // Someone else may have signed in while the system's dialog showed.
        if self.developers.signed_in() != Some(Some(person.clone())) {
            return Err(ApiError::new(
                ErrorCode::Cancelled,
                "someone else signed in while the system verified the person",
            ));
        }
        self.save(|mode| {
            mode.enabled = true;
            mode.person = Some(person.clone());
            mode.turned_off = None;
            mode.known = Some(Known {
                person: person.clone(),
                developer: Some(developer.clone()),
            });
        })
        .await?;
        tracing::info!("developer mode is on");
        self.installer.allow_folders().await;
        self.watch_all();
        self.publish();
        Ok(self.status())
    }

    /// Turns developer mode off: builds stop, watching stops, plugins loaded from folders stop
    /// and keep their data. `reason` says why when it went off by itself.
    async fn turn_off(&self, reason: Option<DevTurnedOff>) {
        let (cancel, installing, watchers, outs) = self.update(|state| {
            state.queued.clear();
            state.waiting.clear();
            let outs: Vec<PathBuf> = state.ready.drain().map(|(_, ready)| ready.out).collect();
            (
                state.cancel.take(),
                state.installing.clone(),
                std::mem::take(&mut state.watchers),
                outs,
            )
        });
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        if let Some(slug) = installing {
            self.installer.cancel(&slug);
        }
        for watcher in watchers.into_values() {
            watcher.abort();
        }
        delete(outs).await;
        let _ = self
            .save(|mode| {
                mode.enabled = false;
                mode.person = None;
                mode.turned_off = reason;
            })
            .await;
        match reason {
            Some(reason) => tracing::info!(?reason, "developer mode went off by itself"),
            None => tracing::info!("developer mode is off"),
        }
        self.installer.stop_folders().await;
        self.publish();
    }

    /// The developer signed in, while developer mode is on.
    fn developer(&self) -> Option<Developer> {
        self.read(|state| match &state.access {
            Access::Developer(developer) if !developer.suspended => Some(developer.clone()),
            _ => None,
        })
    }

    fn folder_plugin(&self, id: &str) -> Result<FolderPlugin, ApiError> {
        self.installer
            .folder_plugins()
            .into_iter()
            .find(|plugin| plugin.id == id)
            .ok_or_else(|| ApiError::not_found("plugin", id))
    }

    /// `plugin.devBuild`: builds the plugin in `folder`. A folder loaded before is built
    /// again as with `plugin.devReload`.
    pub(crate) async fn build_folder(&self, folder: &str) -> Result<DevBuildResult, ApiError> {
        self.require_on()?;
        let folder = checked_folder(folder)?;
        let lock = Arc::clone(&self.building)
            .try_lock_owned()
            .map_err(|_| busy())?;
        let plugin = self
            .installer
            .folder_plugins()
            .into_iter()
            .find(|plugin| plugin.folder == folder)
            .map(|plugin| plugin.id);
        Ok(self.run_build(folder, plugin, false, lock).await)
    }

    /// `plugin.devReload`: builds the plugin `id` again from its folder.
    pub(crate) async fn reload(&self, id: &str) -> Result<DevBuildResult, ApiError> {
        self.require_on()?;
        let plugin = self.folder_plugin(id)?;
        let lock = Arc::clone(&self.building)
            .try_lock_owned()
            .map_err(|_| busy())?;
        Ok(self
            .run_build(plugin.folder, Some(plugin.id), false, lock)
            .await)
    }

    /// `plugin.devCancel`: stops the build or install under way.
    pub(crate) fn cancel(&self) {
        let (cancel, installing) =
            self.read(|state| (state.cancel.clone(), state.installing.clone()));
        if let Some(cancel) = cancel {
            cancel.cancel();
        }
        if let Some(slug) = installing {
            self.installer.cancel(&slug);
        }
    }

    /// The folder of `id` changed: it is built now, or after the build under way.
    fn folder_changed(&self, id: &str) {
        if !self.is_on() {
            return;
        }
        let Ok(plugin) = self.folder_plugin(id) else {
            return;
        };
        if !plugin.auto_reload {
            return;
        }
        match Arc::clone(&self.building).try_lock_owned() {
            Ok(lock) => {
                let Some(dev) = self.me.upgrade() else {
                    return;
                };
                tokio::spawn(async move {
                    let now = fingerprint(&plugin.folder).await;
                    let built = dev.read(|state| state.built_from.get(&plugin.id).copied());
                    if now.is_some() && now == built {
                        drop(lock);
                        dev.next_queued();
                        return;
                    }
                    dev.run_build(plugin.folder, Some(plugin.id), true, lock)
                        .await;
                });
            }
            Err(_) => self.update(|state| {
                if !state.queued.iter().any(|queued| *queued == plugin.id) {
                    state.queued.push_back(plugin.id);
                }
            }),
        }
    }

    fn next_queued(&self) {
        if let Some(id) = self.update(|state| state.queued.pop_front()) {
            self.folder_changed(&id);
        }
    }

    fn edit_build(&self, id: u64, edit: impl FnOnce(&mut DevBuild)) {
        self.update(|state| {
            let Some(build) = state.build.as_mut().filter(|build| build.id == id) else {
                return;
            };
            edit(build);
            if let Some(plugin) = build.plugin.clone() {
                state.last_builds.insert(plugin, build.clone());
            }
        });
    }

    fn on_tool_event(&self, id: u64, event: ToolEvent) {
        let is_line = matches!(event, ToolEvent::Line(_));
        self.edit_build(id, |build| match event {
            ToolEvent::Start(step) => {
                build.step = step;
                build.line = None;
            }
            ToolEvent::End { step, millis, .. } => build.steps.push(DevStepTime { step, millis }),
            ToolEvent::Line(text) => {
                if !text.trim().is_empty() {
                    build.line = Some(text);
                }
            }
            ToolEvent::Diagnostic(problem) => {
                if build.problems.len() < MAX_PROBLEMS {
                    build.problems.push(problem);
                }
            }
        });
        self.publish_progress(!is_line);
    }

    /// One build, from `folder`, of the plugin `plugin` when it is loaded already: built,
    /// checked, and installed unless it is new, comes from another folder or may do more.
    async fn run_build(
        &self,
        folder: PathBuf,
        plugin: Option<String>,
        automatic: bool,
        lock: OwnedMutexGuard<()>,
    ) -> DevBuildResult {
        let cancel = CancellationToken::new();
        let now = self.now();
        let id = self.update(|state| {
            state.builds += 1;
            let build = DevBuild {
                id: state.builds,
                folder: shown(&folder),
                plugin: plugin.clone(),
                automatic,
                state: DevBuildState::Running,
                step: DevBuildStep::Check,
                steps: Vec::new(),
                started_at: now,
                finished_at: None,
                slug: None,
                version: None,
                line: None,
                problems: Vec::new(),
                error: None,
                log: None,
            };
            if let Some(plugin) = &plugin {
                state.last_builds.insert(plugin.clone(), build.clone());
            }
            state.build = Some(build);
            state.cancel = Some(cancel.clone());
            state.builds
        });
        self.publish();
        let print = fingerprint(&folder).await;
        let out = self.builds_dir.join(id.to_string());
        let result = self.build_and_install(&folder, id, &out, &cancel).await;
        let built = match &result {
            Ok(Some(preview)) => Some(preview.plugin.id.clone()),
            _ => plugin.clone(),
        };
        if let (Some(built), Some(print)) = (built, print) {
            self.update(|state| state.built_from.insert(built, print));
        }
        let finished = self.now();
        self.edit_build(id, |build| {
            build.finished_at = Some(finished);
            build.line = None;
            match &result {
                Ok(_) => build.state = DevBuildState::Succeeded,
                Err(Stop::Cancelled) => build.state = DevBuildState::Cancelled,
                Err(Stop::Failed(error, log)) => {
                    build.state = DevBuildState::Failed;
                    build.error = Some(error.clone());
                    build.log.clone_from(log);
                }
            }
        });
        let build = self.update(|state| {
            state.cancel = None;
            state.build.clone()
        });
        let waits = matches!(&result, Ok(Some(_)));
        if !waits {
            delete(vec![out]).await;
        }
        if let (Ok(installed), Some(build)) = (&result, &build) {
            self.update(|state| {
                // What runs now, or waits for the person, is no failed build.
                let plugin = installed
                    .as_ref()
                    .map(|preview| preview.plugin.id.clone())
                    .or_else(|| build.plugin.clone());
                if let Some(plugin) = plugin {
                    state.last_builds.remove(&plugin);
                    if installed.is_none() {
                        state.waiting.remove(&plugin);
                    }
                }
            });
        }
        self.publish();
        drop(lock);
        self.next_queued();
        DevBuildResult {
            build: build.unwrap_or_else(|| empty_build(id, &folder, now)),
            preview: result.ok().flatten(),
        }
    }

    /// Builds `folder` into `out`; installs what it made when that needs nobody's say, or
    /// answers the install panel for it.
    async fn build_and_install(
        &self,
        folder: &Path,
        id: u64,
        out: &Path,
        cancel: &CancellationToken,
    ) -> Result<Option<DevPreview>, Stop> {
        let sdk = {
            let folder = folder.to_owned();
            tokio::task::spawn_blocking(move || sdk::find(&folder))
                .await
                .unwrap_or(Sdk::NotByPath)
        };
        let sdk = match sdk {
            Sdk::Found(root) => Some(root),
            Sdk::NotByPath => None,
            Sdk::Missing(path) => {
                return Err(Stop::Failed(
                    problem(
                        "sdk_not_found",
                        format!("the plugin depends on the SDK at {path}, which is not there"),
                    ),
                    None,
                ));
            }
        };
        {
            let out = out.to_owned();
            let made = tokio::task::spawn_blocking(move || {
                let _ = remove_tree(&out);
                cm_platform::create_private_dir(&out)
            })
            .await;
            if !matches!(made, Ok(Ok(()))) {
                return Err(Stop::Failed(
                    problem("install_failed", "could not make a folder for the build"),
                    None,
                ));
            }
        }
        let request = PackRequest {
            folder: folder.to_owned(),
            out: out.to_owned(),
            sdk,
            language: (self.language)(),
        };
        let end = self
            .packer
            .pack(&request, &|event| self.on_tool_event(id, event), cancel)
            .await;
        if cancel.is_cancelled() {
            return Err(Stop::Cancelled);
        }
        let report = match end {
            PackEnd::Cancelled => return Err(Stop::Cancelled),
            PackEnd::Failed { problem, log } => return Err(Stop::Failed(problem, log)),
            PackEnd::Report(report) => report,
        };
        let found = report.problems(folder);
        self.edit_build(id, |build| {
            if let Some(plugin) = &report.plugin {
                build.slug = Some(plugin.slug.clone());
                build.version = Some(plugin.version.clone());
            }
            let room = MAX_PROBLEMS.saturating_sub(build.problems.len());
            build.problems.extend(found.iter().take(room).cloned());
        });
        if report.outcome != Outcome::Ok {
            let (error, log) = report.failure(folder).unwrap_or_else(|| {
                let first = found
                    .iter()
                    .find(|found| found.severity == DevSeverity::Error)
                    .cloned()
                    .unwrap_or_else(|| problem("build_failed", "the build failed"));
                (first, None)
            });
            return Err(Stop::Failed(error, log));
        }
        let Some(artifact) = report.package().cloned() else {
            return Err(Stop::Failed(
                problem("cm_plugin_failed", "cm-plugin made no package"),
                None,
            ));
        };
        let read = {
            let zip = artifact.file.clone();
            tokio::task::spawn_blocking(move || document::read_manifest(&zip))
                .await
                .map_err(|_| {
                    Stop::Failed(
                        problem("install_failed", "reading the package stopped"),
                        None,
                    )
                })?
        };
        let (manifest, json) = read.map_err(|problem| {
            let mut problem = problem;
            if let Some(file) = &problem.file {
                problem.file = Some(folder.join(file).to_string_lossy().into_owned());
            }
            Stop::Failed(problem, None)
        })?;
        let developer = self.developer().ok_or_else(|| {
            Stop::Failed(
                problem(
                    "install_failed",
                    "the store does not say you are a developer",
                ),
                None,
            )
        })?;
        let number = self
            .installer
            .next_folder_build(&manifest.slug)
            .await
            .map_err(|error| Stop::Failed(install_problem(&error), None))?;
        let made = document::make(&artifact, manifest, &json, &developer, number, self.now());
        self.installer
            .check_folder(&made.document)
            .map_err(|error| Stop::Failed(install_problem(&error), None))?;
        let document = &made.document;
        if let Some(block) = self
            .installer
            .folder_block(&document.slug, &document.version)
        {
            return Err(Stop::Failed(
                problem(
                    "plugin_blocked",
                    format!("the store's blocklist stops this plugin: {}", block.reason),
                ),
                None,
            ));
        }
        let language = (self.language)();
        let preview = document::preview(&made, &developer, None, language);
        let existing = self
            .installer
            .folder_plugins()
            .into_iter()
            .find(|plugin| plugin.id == document.plugin);
        let added = match self.installer.running(&document.plugin) {
            Some(running) => {
                let before =
                    app_store::abilities(&running.document, &running.manifest.whys(), language);
                document::added(&before, &preview.abilities)
            }
            None => preview.abilities.clone(),
        };
        let shown_folder = shown(folder);
        let same_folder = existing
            .as_ref()
            .is_some_and(|plugin| plugin.folder == folder);
        let preview = DevPreview {
            plugin: preview,
            folder: shown_folder,
            added,
            replaces: existing
                .as_ref()
                .filter(|plugin| plugin.folder != folder)
                .map(|plugin| shown(&plugin.folder)),
        };
        let package = FolderPackage {
            zip: artifact.file.clone(),
            document: document.clone(),
            slug: folder_slug(&document.slug),
        };
        let origin = FolderOrigin {
            folder: folder.to_owned(),
            publisher: Some(developer.name.clone()),
        };
        if same_folder && is_nothing(&preview.added) {
            self.install_now(id, &package, &origin).await?;
            return Ok(None);
        }
        let build = self.read(|state| state.build.clone().filter(|build| build.id == id));
        let dropped = self.update(|state| {
            let plugin = document.plugin.clone();
            let mut dropped: Vec<PathBuf> = Vec::new();
            state.ready.retain(|_, ready| {
                let keep = ready.package.document.plugin != plugin;
                if !keep {
                    dropped.push(ready.out.clone());
                }
                keep
            });
            while state.ready.len() >= MAX_READY {
                let Some(oldest) = state
                    .ready
                    .iter()
                    .min_by_key(|(_, ready)| ready.build.id)
                    .map(|(key, _)| key.clone())
                else {
                    break;
                };
                if let Some(ready) = state.ready.remove(&oldest) {
                    dropped.push(ready.out);
                }
            }
            if let Some(build) = build {
                state.ready.insert(
                    document.package.sha256.clone(),
                    Ready {
                        build,
                        package: package.clone(),
                        origin: origin.clone(),
                        out: out.to_owned(),
                    },
                );
            }
            if same_folder {
                state.waiting.insert(plugin, preview.clone());
            }
            dropped
        });
        delete(dropped).await;
        Ok(Some(preview))
    }

    /// Installs a build of a plugin loaded before, as part of build `id`.
    async fn install_now(
        &self,
        id: u64,
        package: &FolderPackage,
        origin: &FolderOrigin,
    ) -> Result<(), Stop> {
        self.edit_build(id, |build| {
            build.step = DevBuildStep::Install;
            build.line = None;
        });
        self.update(|state| state.installing = Some(package.slug.clone()));
        self.publish();
        let started = Instant::now();
        let installed = self
            .installer
            .install_folder(package, origin, Vec::new())
            .await;
        let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.update(|state| state.installing = None);
        self.edit_build(id, |build| {
            build.steps.push(DevStepTime {
                step: DevBuildStep::Install,
                millis,
            });
        });
        match installed {
            Ok(()) => Ok(()),
            Err(error) if error.code == ErrorCode::Cancelled => Err(Stop::Cancelled),
            Err(error) => Err(Stop::Failed(install_problem(&error), None)),
        }
    }

    /// `plugin.devInstall`: installs a build the person saw the install panel of.
    pub(crate) async fn install(
        &self,
        package: &str,
        accounts: Vec<InstanceId>,
    ) -> Result<(), ApiError> {
        self.require_on()?;
        let lock = Arc::clone(&self.building)
            .try_lock_owned()
            .map_err(|_| busy())?;
        // Taken once it is installed: whatever stops it on the way, the same install panel can
        // ask again with the same package.
        let ready = self
            .read(|state| state.ready.get(package).cloned())
            .ok_or_else(|| ApiError::not_found("package", package))?;
        let plugin = ready.package.document.plugin.clone();
        let mut build = ready.build.clone();
        build.plugin = Some(plugin.clone());
        build.state = DevBuildState::Running;
        build.step = DevBuildStep::Install;
        build.finished_at = None;
        build.line = None;
        let id = build.id;
        let waiting = self.update(|state| {
            state.build = Some(build);
            state.installing = Some(ready.package.slug.clone());
            state.waiting.remove(&plugin)
        });
        self.publish();
        let started = Instant::now();
        let installed = self
            .installer
            .install_folder(&ready.package, &ready.origin, accounts)
            .await;
        let millis = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let finished = self.now();
        self.update(|state| state.installing = None);
        self.edit_build(id, |build| {
            build.steps.push(DevStepTime {
                step: DevBuildStep::Install,
                millis,
            });
            build.finished_at = Some(finished);
            match &installed {
                Ok(()) => build.state = DevBuildState::Succeeded,
                Err(error) if error.code == ErrorCode::Cancelled => {
                    build.state = DevBuildState::Cancelled;
                }
                Err(error) => {
                    build.state = DevBuildState::Failed;
                    build.error = Some(install_problem(error));
                }
            }
        });
        if installed.is_ok() {
            self.update(|state| {
                state.ready.remove(package);
                state.last_builds.remove(&plugin);
            });
            if let Ok(loaded) = self.folder_plugin(&plugin)
                && loaded.auto_reload
            {
                self.watch(&loaded);
            }
            delete(vec![ready.out]).await;
        } else if let Some(waiting) = waiting {
            self.update(|state| state.waiting.insert(plugin, waiting));
        }
        self.publish();
        drop(lock);
        self.next_queued();
        installed
    }

    /// `plugin.devSetAutoReload`.
    pub(crate) async fn set_auto_reload(&self, id: &str, enabled: bool) -> Result<(), ApiError> {
        let plugin = self.folder_plugin(id)?;
        self.installer.set_auto_reload(id, enabled).await?;
        if enabled && self.is_on() {
            self.watch(&plugin);
        } else {
            self.unwatch(id);
        }
        self.publish();
        Ok(())
    }

    /// `plugin.devRemove`.
    pub(crate) async fn remove(&self, id: &str, delete_data: bool) -> Result<(), ApiError> {
        self.folder_plugin(id)?;
        self.unwatch(id);
        let outs = self.update(|state| {
            state.queued.retain(|queued| queued != id);
            state.built_from.remove(id);
            state.waiting.remove(id);
            state.last_builds.remove(id);
            let mut outs = Vec::new();
            state.ready.retain(|_, ready| {
                let keep = ready.package.document.plugin != id;
                if !keep {
                    outs.push(ready.out.clone());
                }
                keep
            });
            outs
        });
        delete(outs).await;
        let removed = self.installer.remove_folder(id, delete_data).await;
        self.publish();
        removed
    }

    fn watch_all(&self) {
        for plugin in self.installer.folder_plugins() {
            if plugin.auto_reload {
                self.watch(&plugin);
            }
        }
    }

    /// Builds `plugin` again whenever its folder changed and then stayed as it is.
    fn watch(&self, plugin: &FolderPlugin) {
        let weak = self.me.clone();
        let (id, folder, timing) = (plugin.id.clone(), plugin.folder.clone(), self.timing);
        // From what the running build was made of: a change made while it was built counts.
        let built = self.read(|state| state.built_from.get(&plugin.id).copied());
        let task = tokio::spawn(async move {
            let started = Instant::now();
            let first = match built {
                Some(print) => Some(print),
                None => fingerprint(&folder).await,
            };
            let mut settling = Settling::new(first);
            loop {
                tokio::time::sleep(timing.look_every).await;
                let now = fingerprint(&folder).await;
                if settling.look(now, started.elapsed(), timing.quiet) {
                    let Some(dev) = weak.upgrade() else {
                        return;
                    };
                    dev.folder_changed(&id);
                }
            }
        });
        if let Some(before) = self.update(|state| {
            state
                .watchers
                .insert(plugin.id.clone(), task.abort_handle())
        }) {
            before.abort();
        }
    }

    fn unwatch(&self, id: &str) {
        if let Some(watcher) = self.update(|state| state.watchers.remove(id)) {
            watcher.abort();
        }
    }
}

async fn fingerprint(folder: &Path) -> Option<u64> {
    let folder = folder.to_owned();
    tokio::task::spawn_blocking(move || watch::fingerprint(&folder))
        .await
        .ok()
        .flatten()
}

async fn delete(folders: Vec<PathBuf>) {
    if folders.is_empty() {
        return;
    }
    let _ = tokio::task::spawn_blocking(move || {
        for folder in folders {
            let _ = remove_tree(&folder);
        }
    })
    .await;
}

fn is_nothing(abilities: &PluginAbilities) -> bool {
    abilities.is_empty()
}

fn empty_build(id: u64, folder: &Path, at: Timestamp) -> DevBuild {
    DevBuild {
        id,
        folder: shown(folder),
        plugin: None,
        automatic: false,
        state: DevBuildState::Failed,
        step: DevBuildStep::Check,
        steps: Vec::new(),
        started_at: at,
        finished_at: Some(at),
        slug: None,
        version: None,
        line: None,
        problems: Vec::new(),
        error: None,
        log: None,
    }
}

/// An absolute folder that exists, as the system names it.
fn checked_folder(folder: &str) -> Result<PathBuf, ApiError> {
    let path = Path::new(folder);
    if !path.is_absolute() {
        return Err(
            ApiError::invalid_request("the folder is a whole path").with_param("field", "folder")
        );
    }
    let found = std::fs::canonicalize(path).map_err(|_| ApiError::not_found("folder", folder))?;
    if !found.is_dir() {
        return Err(ApiError::invalid_request("not a folder").with_param("field", "folder"));
    }
    Ok(plain(found))
}

/// Without Windows' `\\?\` before a drive letter, which nobody reads.
fn plain(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\")
            && rest.as_bytes().get(1) == Some(&b':')
        {
            return PathBuf::from(rest);
        }
    }
    path
}

fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn busy() -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        "another plugin is being built or installed",
    )
    .with_param("reason", "build")
}

fn not_developer(reason: &str) -> ApiError {
    ApiError::new(
        ErrorCode::NotDeveloper,
        "developer mode is for developers at the store",
    )
    .with_param("reason", reason)
}

/// What installing said, as a build's problem.
fn install_problem(error: &ApiError) -> DevProblem {
    let code = match error.param("reason") {
        Some("scope_not_allowed") => "official_only",
        _ => "install_failed",
    };
    let message = match error.param("reason") {
        Some(reason) => format!("{} ({reason})", error.message),
        None => error.message.clone(),
    };
    problem(code, message)
}

fn guard<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
