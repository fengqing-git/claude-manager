//! Plugins on this computer as the app manages them (`plugin.*`, `docs/app-store.md`): what is
//! installed, the install panel, installing, updating and removing, and the plugins' own pages.
//! Plugins themselves never reach any of this.

use cm_model::{InstanceId, Language};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The most log lines `plugin.logs` answers.
pub const MAX_PLUGIN_LOG_LINES: u32 = 1000;
/// The most bytes of JSON text a plugin's page sends it at once, or it sends its page.
pub const MAX_PLUGIN_UI_MESSAGE_BYTES: usize = 1024 * 1024;
/// How long a removed plugin's data is kept for `plugin.restore`, in days.
pub const PLUGIN_RESTORE_DAYS: u32 = 7;
/// The largest file of a plugin's pages `plugin.uiFile` hands on.
pub const MAX_PLUGIN_UI_FILE_BYTES: u64 = 10 * 1024 * 1024;

/// Where a plugin works.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginKind {
    /// In the app, for every account.
    App,
    /// In the accounts it is attached to: tools and texts for their Claude.
    Account,
}

/// Who a publisher is to the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PublisherTier {
    Regular,
    /// Known to Claude Manager.
    Partner,
    /// Claude Manager itself.
    Official,
}

/// Whether a plugin runs here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginSupport {
    Supported,
    /// It needs a newer version of the app (its `minApp`).
    NeedsNewerApp,
    /// It has no program for this kind of computer.
    Unsupported,
}

/// What a plugin may do, in three groups and a fixed order (`docs/plugins.md`, 能力).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginAbilities {
    /// What it can see.
    pub sees: Vec<PluginAbility>,
    /// What it can do.
    pub does: Vec<PluginAbility>,
    /// Where it connects, one host each.
    pub connects: Vec<PluginAbility>,
}

impl PluginAbilities {
    pub fn is_empty(&self) -> bool {
        self.sees.is_empty() && self.does.is_empty() && self.connects.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginAbility {
    /// The scope, such as `chat.send`; `network` for a host it connects to.
    pub scope: String,
    /// The host, for `network`.
    pub host: Option<String>,
    /// The sentence the app says for it.
    pub text: String,
    /// Why, in the publisher's words; `None` when they didn't say.
    pub why: Option<String>,
}

/// `plugin.list` and the `plugin.changed` event: everything about the plugins here, whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugins {
    /// In the order they were installed.
    pub plugins: Vec<InstalledPlugin>,
    /// Removed in the last [`PLUGIN_RESTORE_DAYS`] days, newest first: `plugin.restore` brings
    /// one back with its data.
    pub removed: Vec<RemovedPlugin>,
    /// Plugins update by themselves while the app is idle.
    pub auto_update: bool,
    /// When the store last answered a check for newer versions; `None` until it first does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub checked_at: Option<Timestamp>,
}

/// A plugin installed on this computer. Everything it may do comes from its signed package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstalledPlugin {
    /// Its id in the store, for the other `plugin.*` methods.
    pub id: String,
    pub slug: String,
    /// As its manifest names it.
    pub name: String,
    pub version: String,
    pub build: u32,
    pub kind: PluginKind,
    pub native: bool,
    pub tier: PublisherTier,
    /// The publisher's name as the store gave it at install; `None` when unknown.
    pub publisher: Option<String>,
    /// The person's switch.
    pub enabled: bool,
    pub state: PluginState,
    /// Set when the store's blocklist stops it.
    pub blocked: Option<PluginBlock>,
    /// The accounts an account-level plugin is attached to; empty for app-level ones.
    pub accounts: Vec<InstanceId>,
    /// The shared folders the person picked for the conversations it may open, as Mac paths;
    /// empty: it opens none. Only a plugin granted `chat.send` uses them.
    #[serde(default)]
    pub folders: Vec<String>,
    /// In the app's language.
    pub abilities: PluginAbilities,
    /// Its pages in the app.
    pub placements: Vec<PluginPlacement>,
    /// A newer version the last check found; `plugin.update` installs it.
    pub update: Option<PluginVersion>,
    /// Its publisher is working on it, as the store said at the last check.
    pub maintenance: bool,
    pub installed_at: Timestamp,
    pub updated_at: Timestamp,
    /// The newer version that could not be installed, while it is still the newest; gone once
    /// an update is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub failed_update: Option<PluginFailedUpdate>,
    /// An install or update of it is under way, whoever started it; `plugin.progress` says how
    /// far along.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub updating: bool,
    /// Set for a plugin loaded from a folder in developer mode (`plugin.devStatus` has the
    /// rest): its `slug` is one of its own, which the store never gives, and it has no store
    /// updates, reports or 7 days to restore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub dev: Option<crate::plugin_dev::InstalledDevSource>,
}

/// A newer version that could not be installed: the plugin stays on its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginFailedUpdate {
    pub version: String,
    pub build: u32,
    pub at: Timestamp,
    pub reason: PluginUpdateFailure,
}

/// Why a newer version could not be installed, for the app to say in its own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginUpdateFailure {
    /// The store could not be reached or did not hand it over, or the download broke off.
    /// Automatic updates try it again.
    Download,
    /// The package did not match its signed document, or is not one this app installs.
    Package,
    /// It needs a newer version of the app.
    NeedsNewerApp,
    /// It could not be got ready to run on this computer.
    Prepare,
    /// It did not start, so the version before went on running.
    Start,
    /// It kept stopping in its first minute, so the version before runs again.
    Crashed,
    /// The store's blocklist stops that version.
    Blocked,
    /// Anything else, such as a full disk; also what an older app makes of a newer reason.
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginState {
    /// Running, or for an account-level plugin, attached to its accounts.
    Running,
    /// Starting, or switching to another version.
    Starting,
    /// Turned off, by the person or by the blocklist.
    Stopped,
    /// Stopped after an error; its log tells why.
    Failed,
}

/// Why the store's blocklist stops a plugin. It is signed by the Claude Manager server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginBlock {
    pub action: PluginBlockAction,
    /// For the person: one line, at most 500 characters.
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginBlockAction {
    /// Stopped and can't be started; its data stays.
    Disable,
    /// Removed with its data.
    Uninstall,
}

/// One of a plugin's pages in the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginPlacement {
    /// Its `id` in the manifest; the `page` of `plugin.uiCall` and the `plugin.ui*` events.
    pub id: String,
    pub place: PluginPlace,
    /// Its HTML file in the package, such as `ui/index.html`.
    pub entry: String,
    /// In the app's language.
    pub title: String,
    /// It shows in a small window above all others, which only the plugin opens
    /// ([`crate::FloatingWindow`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub floating: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginPlace {
    Sidebar,
    Settings,
    CrewPanel,
    Toolbar,
    Window,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginVersion {
    pub version: String,
    pub build: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RemovedPlugin {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub version: String,
    pub removed_at: Timestamp,
    /// When its data goes for good.
    pub restorable_until: Timestamp,
}

/// An installed plugin, by its `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginTarget {
    pub plugin: String,
}

/// `plugin.preview`: what the install panel shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PreviewPlugin {
    pub slug: String,
    /// A version of its history; the current one when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    /// The language of its texts; the app's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub language: Option<Language>,
}

/// The install panel. What the plugin may do and who signed it come from its signed package,
/// checked before this answers; its name, icon and the publisher's reasons come from the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginPreview {
    pub id: String,
    pub slug: String,
    /// The language its texts are in.
    pub language: Language,
    pub name: String,
    /// For `store.image`.
    pub icon: Option<String>,
    pub publisher: String,
    pub tier: PublisherTier,
    pub version: String,
    pub build: u32,
    pub kind: PluginKind,
    pub native: bool,
    pub min_app: String,
    pub support: PluginSupport,
    /// Bytes to download.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    pub abilities: PluginAbilities,
    /// Set when the store's blocklist stops this version: it can't be installed.
    pub blocked: Option<PluginBlock>,
    /// The package shown, for `plugin.install`.
    pub package: String,
}

/// `plugin.install`: installs what `plugin.preview` showed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstallPlugin {
    pub slug: String,
    /// The preview's `package`; `conflict` when the store has another one now, so the panel
    /// can be shown again.
    pub package: String,
    /// For an account-level plugin, the accounts to attach it to (at least one); empty for an
    /// app-level one.
    #[serde(default)]
    pub accounts: Vec<InstanceId>,
    /// The shared folders the conversations it opens may read, as [`SetPluginFolders`] takes
    /// them; none leaves it unable to open one until the person picks some.
    #[serde(default)]
    pub folders: Vec<String>,
}

/// An install or update under way, by the plugin's slug.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginSlug {
    pub slug: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetPluginEnabled {
    pub plugin: String,
    pub enabled: bool,
}

/// `plugin.setAccounts`: the accounts an account-level plugin is attached to, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetPluginAccounts {
    pub plugin: String,
    pub accounts: Vec<InstanceId>,
}

/// Most folders the person picks for one plugin's conversations.
pub const MAX_PLUGIN_FOLDERS: usize = 16;

/// `plugin.setFolders`: the shared folders a plugin's conversations may read, whole, as Mac
/// paths of folders shared with at least one account (at most [`MAX_PLUGIN_FOLDERS`]). Its
/// conversations open in one of them, or in a folder inside one, and read nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetPluginFolders {
    pub plugin: String,
    pub folders: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetPluginAutoUpdate {
    pub enabled: bool,
}

/// The `plugin.progress` event, at most four a second for each plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginProgress {
    pub slug: String,
    pub phase: PluginPhase,
    /// While downloading.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub received_bytes: u64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginPhase {
    Downloading,
    /// Checking the package against its signed document.
    Verifying,
    Unpacking,
    /// Getting its program ready to run.
    Preparing,
    Starting,
}

/// `plugin.logs`: the newest lines of a plugin's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginLogsQuery {
    pub plugin: String,
    /// At most [`MAX_PLUGIN_LOG_LINES`]; 200 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub lines: Option<u32>,
}

/// Oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginLogLine {
    pub at: Timestamp,
    pub level: PluginLogLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginLogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// `plugin.uiCall`: JSON text a plugin's page sends the plugin.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginUiCall {
    pub plugin: String,
    /// The placement's `id`.
    pub page: String,
    /// At most [`MAX_PLUGIN_UI_MESSAGE_BYTES`].
    pub json: String,
}

/// The `plugin.uiMessage` event: JSON text a plugin sends one of its pages; lost when the page
/// is not open.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginUiMessage {
    pub plugin: String,
    pub page: String,
    pub json: String,
}

macro_rules! debug_without_json {
    ($name:ident) => {
        impl std::fmt::Debug for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter
                    .debug_struct(stringify!($name))
                    .field("plugin", &self.plugin)
                    .field("page", &self.page)
                    .field("json_bytes", &self.json.len())
                    .finish()
            }
        }
    };
}

debug_without_json!(PluginUiCall);
debug_without_json!(PluginUiMessage);

/// `plugin.uiFile`: a file of a plugin's pages, for the app's shell to serve them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginUiFileQuery {
    pub slug: String,
    /// Its path in the package, under `ui/`.
    pub path: String,
}

/// A file of the version of a plugin that runs, as its signed document lists it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginUiFile {
    /// As its extension says, such as `text/html`.
    pub content_type: String,
    /// Its bytes, at most [`MAX_PLUGIN_UI_FILE_BYTES`], in base64.
    pub base64: String,
}

impl std::fmt::Debug for PluginUiFile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginUiFile")
            .field("content_type", &self.content_type)
            .field("encoded_bytes", &self.base64.len())
            .finish()
    }
}

/// The `plugin.uiOpen` event: a plugin asks to show one of its pages, as if the person had
/// opened it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginUiPage {
    pub plugin: String,
    pub page: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn app_level_installs_name_no_accounts() {
        let install: InstallPlugin =
            serde_json::from_value(json!({"slug": "weather-helper", "package": "ab"})).unwrap();
        assert!(install.accounts.is_empty() && install.folders.is_empty());
        assert_eq!(
            serde_json::to_value(&install).unwrap(),
            json!({"slug": "weather-helper", "package": "ab", "accounts": [], "folders": []})
        );
        assert!(
            serde_json::from_value::<InstallPlugin>(json!({"slug": "a", "package": "b", "x": 1}))
                .is_err()
        );
    }

    #[test]
    fn lists_from_older_and_newer_daemons_still_read() {
        let older: InstalledPlugins =
            serde_json::from_value(json!({"plugins": [], "removed": [], "autoUpdate": true}))
                .unwrap();
        assert_eq!(older.checked_at, None);
        assert_eq!(
            serde_json::to_value(&older).unwrap(),
            json!({"plugins": [], "removed": [], "autoUpdate": true})
        );

        let failed: PluginFailedUpdate = serde_json::from_value(json!({
            "version": "1.3.0", "build": 2, "at": "2026-12-12T08:00:00Z", "reason": "somethingNew"
        }))
        .unwrap();
        assert_eq!(failed.reason, PluginUpdateFailure::Other);
        assert_eq!(
            serde_json::to_value(PluginUpdateFailure::NeedsNewerApp).unwrap(),
            json!("needsNewerApp")
        );
    }

    #[test]
    fn page_messages_never_print_their_text() {
        let call = PluginUiCall {
            plugin: "p".into(),
            page: "main".into(),
            json: r#"{"secret":1}"#.into(),
        };
        assert_eq!(
            format!("{call:?}"),
            r#"PluginUiCall { plugin: "p", page: "main", json_bytes: 12 }"#
        );
    }
}
