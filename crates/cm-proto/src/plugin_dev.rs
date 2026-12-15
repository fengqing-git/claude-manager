//! Developer mode (`plugin.dev*`, `docs/plugins.md` 在自己電腦上開發): a developer at the store
//! builds a plugin from a folder on this computer with the bundled `cm-plugin`, installs it the
//! way store plugins are installed but under a slug and id of its own, has it rebuilt when its
//! files change, and sees what it does. Only on this computer, and only after the system
//! verified the person. Plugins themselves never reach any of this.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::plugin::{PluginAbilities, PluginLogLevel, PluginPreview};

/// What a plugin loaded from a folder runs as: `dev--<slug>`, a form the store never gives.
pub const DEV_SLUG_PREFIX: &str = "dev--";
/// How long a folder stays unchanged before a change in it is built, in milliseconds.
pub const DEV_RELOAD_QUIET_MS: u64 = 1000;
/// The most events [`PluginUsage::events`] lists.
pub const MAX_PLUGIN_USAGE_EVENTS: usize = 50;
/// The most log lines `plugin.devLogs` answers at once.
pub const MAX_DEV_LOG_LINES: usize = 1000;

/// `plugin.devStatus` and the `plugin.devChanged` event, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevStatus {
    /// Whether the person signed in may use developer mode, as the store last said.
    pub access: DevAccess,
    /// Their tier at the store, while `access` is `developer`.
    pub tier: Option<crate::PublisherTier>,
    /// Developer mode is on, on this computer.
    pub enabled: bool,
    /// Why developer mode last went off by itself; gone once it is turned on again.
    pub turned_off: Option<DevTurnedOff>,
    /// The build under way, or else the last one.
    pub build: Option<DevBuild>,
    /// The plugins loaded from folders, in the order they were first loaded. `plugin.list`
    /// has them too, with `dev` set.
    pub plugins: Vec<DevPlugin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DevAccess {
    /// Nobody is signed in.
    SignedOut,
    /// The store is being asked.
    Checking,
    /// The store could not be asked and has never answered for this person.
    Unknown,
    NotDeveloper,
    /// The store suspended them as a developer.
    Suspended,
    Developer,
}

/// Why developer mode went off without the person turning it off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DevTurnedOff {
    SignedOut,
    /// Someone else signed in.
    OtherPerson,
    /// The store says they are no longer a developer, or suspended them.
    NotDeveloper,
}

/// A plugin loaded from a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevPlugin {
    /// As `plugin.list` and the other `plugin.*` methods know it; never a store plugin's id.
    pub id: String,
    /// As its manifest says. It runs as [`DEV_SLUG_PREFIX`] + this, apart from a store plugin
    /// with the same slug.
    pub slug: String,
    pub name: String,
    /// The folder it is built from.
    pub folder: String,
    /// A change in the folder builds it again and switches to the new version.
    pub auto_reload: bool,
    /// The version that runs, as its manifest says, and which build of the folder it is.
    pub version: String,
    pub build: u32,
    /// When the version that runs was installed.
    pub loaded_at: Timestamp,
    /// The newest build of its folder that did not become the version that runs, because it
    /// is under way, failed or was cancelled; gone once a build of it is installed.
    pub last_build: Option<DevBuild>,
    /// A build that may do more than the version that runs: it waits for the person to allow
    /// it (`plugin.devInstall` with its `package`); the version before goes on running.
    pub waiting: Option<DevPreview>,
}

/// One run of `cm-plugin pack` on a folder, and installing what it made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevBuild {
    /// Counts up from 1 while the daemon runs.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub id: u64,
    pub folder: String,
    /// The plugin loaded from it, when it is loaded already.
    pub plugin: Option<String>,
    /// Started by a change in the folder.
    pub automatic: bool,
    pub state: DevBuildState,
    /// The step under way, or the one it stopped at.
    pub step: DevBuildStep,
    /// Each step done so far, in order, with how long it took.
    pub steps: Vec<DevStepTime>,
    pub started_at: Timestamp,
    pub finished_at: Option<Timestamp>,
    /// The plugin as its manifest says, once cm-plugin read it.
    pub slug: Option<String>,
    pub version: Option<String>,
    /// The newest line the tools wrote, while it runs.
    pub line: Option<String>,
    /// What the checks and the compiler found, in the order they found it.
    pub problems: Vec<DevProblem>,
    /// Why it stopped, when it failed: one of `problems`' kind, the main one.
    pub error: Option<DevProblem>,
    /// The tools' last lines, when it failed.
    pub log: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DevBuildState {
    Running,
    /// Built and checked; installed too, unless it waits for the person.
    Succeeded,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DevBuildStep {
    /// cm-plugin checks the manifest, the files and the dependencies.
    Check,
    /// cm-plugin downloads the dependencies.
    Fetch,
    /// The compiler.
    Build,
    /// cm-plugin makes the package.
    Pack,
    /// The app checks the package, unpacks it, gets it ready and starts it, as for a store
    /// plugin.
    Install,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevStepTime {
    pub step: DevBuildStep,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub millis: u64,
}

/// Something a build found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevProblem {
    /// cm-plugin's code (`build_failed`, `rust_missing`, `unknown_scope`, …, `docs/plugins.md`),
    /// `compiler` for what the compiler said, or the app's own: `cm_plugin_missing`,
    /// `sdk_not_found`, `native_unsupported`, `official_only`, `not_a_plugin`,
    /// `install_failed`.
    pub code: String,
    pub severity: DevSeverity,
    /// From cm-plugin in the app's language (English where cm-plugin has none, as for
    /// Japanese), from the compiler as it wrote it; for the app's own codes, English for the
    /// log (the app says it in its words).
    pub message: String,
    /// The file it is about, as a whole path on this computer.
    pub file: Option<String>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DevSeverity {
    Error,
    Warning,
    /// A setting cm-plugin does not use, said so the developer knows.
    Ignored,
}

/// `plugin.devSetEnabled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDevMode {
    pub enabled: bool,
}

/// `plugin.devBuild`: build the plugin in `folder`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevBuildRequest {
    /// A whole path.
    pub folder: String,
}

/// What a build came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevBuildResult {
    pub build: DevBuild,
    /// When it built and was not installed yet: what installing it does.
    pub preview: Option<DevPreview>,
}

/// The install panel for a build: the store plugin's panel, with the developer as publisher,
/// no icon, and the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevPreview {
    /// `icon` is always `None`; `package` is for `plugin.devInstall`.
    pub plugin: PluginPreview,
    pub folder: String,
    /// What it may do beyond the version that runs; for a first load, everything. Empty: a
    /// reload installs it without asking.
    pub added: PluginAbilities,
    /// The folder of the plugin with the same slug loaded before, which it replaces.
    pub replaces: Option<String>,
}

/// `plugin.devInstall`: installs a build `plugin.devBuild` or `waiting` showed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevInstall {
    /// The preview's `plugin.package`.
    pub package: String,
    /// For an account-level plugin, the accounts to attach it to: at least one the first time;
    /// left empty for one loaded before, the ones it has.
    #[serde(default)]
    pub accounts: Vec<InstanceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDevAutoReload {
    pub plugin: String,
    pub enabled: bool,
}

/// `plugin.devRemove`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveDevPlugin {
    pub plugin: String,
    /// Deletes its data too. Kept, it is there again for the next folder loaded with its slug.
    pub delete_data: bool,
}

/// `plugin.devLogs`: a plugin's log, for following it as it grows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevLogsQuery {
    pub plugin: String,
    /// The `seq` of the last line already shown; the newest lines when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub after: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevLogs {
    /// Oldest first, at most [`MAX_DEV_LOG_LINES`].
    pub lines: Vec<DevLogLine>,
    /// The newest line's `seq`, for the next `after`; 0 while the log is empty.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub last: u64,
    /// Lines after `after` were dropped before they could be shown: the log keeps the newest
    /// ones only.
    pub skipped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevLogLine {
    /// Counts up from 1 for each plugin while the daemon runs, across its restarts.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub seq: u64,
    pub at: Timestamp,
    pub level: PluginLogLevel,
    /// Plain text as the plugin or the app wrote it.
    pub message: String,
}

/// `plugin.devUsage`: what a plugin did and what it costs, since the daemon started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginUsage {
    pub plugin: String,
    /// When counting began: the daemon's start, or the plugin's first start after it.
    pub since: Timestamp,
    /// By method, the most called first.
    pub methods: Vec<PluginMethodUsage>,
    pub resources: PluginResources,
    /// The events it was sent, newest first, at most [`MAX_PLUGIN_USAGE_EVENTS`]; their
    /// content is never kept.
    pub events: Vec<PluginEventSeen>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginMethodUsage {
    /// Its public name, such as `accounts.list`, or the subscription's event name.
    pub method: String,
    /// Every call, refused ones included.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub calls: u64,
    /// Refused, by reason, the most frequent first.
    pub denied: Vec<PluginDenial>,
    /// Refused because it called too often.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub rate_limited: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginDenial {
    /// The error code it was answered, with its `reason` after a colon when it has one, such
    /// as `denied` or `denied:no_force`.
    pub reason: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginResources {
    /// Share of one processor core since the reading before, in percent; `None` while it does
    /// not run or until two readings.
    pub cpu_percent: Option<f64>,
    /// Its process's memory (physical footprint); `None` while it does not run.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub memory_bytes: Option<u64>,
    /// The most memory it may use; `None` without a limit (official plugins).
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub memory_limit_bytes: Option<u64>,
    /// The longest it may keep the processor without yielding, in milliseconds.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub busy_limit_ms: Option<u64>,
    pub running_since: Option<Timestamp>,
    /// Times its process started again after it stopped by itself.
    pub restarts: u32,
    pub last_restart: Option<PluginRestart>,
    /// Calls the app made to it that it did not answer in time.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub timeouts: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginRestart {
    pub at: Timestamp,
    /// Why its process stopped before, as the log says it.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginEventSeen {
    /// The event's name, such as `account.usage`.
    pub kind: String,
    pub at: Timestamp,
}

/// Set on a plugin in `plugin.list` that was loaded from a folder in developer mode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstalledDevSource {
    /// As its manifest says; the plugin's own `slug` is [`DEV_SLUG_PREFIX`] + this.
    pub slug: String,
    pub folder: String,
}
