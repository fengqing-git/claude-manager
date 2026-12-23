//! `plugins/installed.json`: the plugins installed here, those removed in the last seven days,
//! and the auto-update switch. It is written whole in one rename after every change, so
//! whenever the computer stops it says what was there before the change or after it.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use cm_model::{InstanceId, Language};
use cm_proto::{PluginKind, PluginUpdateFailure, PublisherTier};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::layout::write_atomically;
use super::names::{folder_slug, is_plugin_id, is_slug};
use super::release::Release;
use crate::app_store::plugin_name;

/// The only layout of the file this version writes and reads.
const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct State {
    pub(crate) v: u32,
    pub(crate) auto_update: bool,
    /// When the store last answered a check for newer releases.
    #[serde(default)]
    pub(crate) checked_at: Option<Timestamp>,
    /// In the order they were installed.
    pub(crate) plugins: Vec<Record>,
    /// Newest first.
    pub(crate) removed: Vec<Removed>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            v: VERSION,
            auto_update: true,
            checked_at: None,
            plugins: Vec::new(),
            removed: Vec::new(),
        }
    }
}

/// An installed plugin. What it is and may do is in the signed document beside its release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Record {
    /// Its id in the store.
    pub(crate) id: String,
    pub(crate) slug: String,
    /// As its manifest names it, for when its release can't be read.
    pub(crate) name: String,
    /// The manifest's names by language; lists written before they were kept have none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) kind: PluginKind,
    pub(crate) native: bool,
    pub(crate) tier: PublisherTier,
    /// The publisher's name as the store gave it at install.
    pub(crate) publisher: Option<String>,
    pub(crate) current: Release,
    /// The release before, kept to go back to.
    pub(crate) previous: Option<Release>,
    /// A newer release being switched to. `current` stays what runs until it has started; a
    /// switch the daemon did not see through is given up at the next start.
    pub(crate) pending: Option<Release>,
    /// `current` was switched to within the last minute and goes back to `previous` if it keeps
    /// failing. Still set at a start, the minute starts again.
    pub(crate) trial: bool,
    /// The person's switch.
    pub(crate) enabled: bool,
    /// The accounts an account-level plugin is attached to.
    pub(crate) accounts: Vec<InstanceId>,
    /// The shared folders the person picked for its conversations, as Mac paths; lists written
    /// before there were any have none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) folders: Vec<String>,
    /// A newer release the last check found.
    pub(crate) update: Option<Release>,
    /// The last newer release that could not be installed, and why, while it is still the
    /// newest.
    pub(crate) failed_update: Option<FailedUpdate>,
    /// Its publisher was working on it at the last check.
    pub(crate) maintenance: bool,
    /// The store's blocklist removed it with its data; this record is left to say why.
    pub(crate) purged: Option<String>,
    pub(crate) installed_at: Timestamp,
    pub(crate) updated_at: Timestamp,
    /// Loaded from a folder in developer mode, not from the store: its id and `slug` are its
    /// own, it runs only while developer mode is on, and it has no updates, reports or seven
    /// days to restore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) dev: Option<FromFolder>,
}

/// Where a plugin loaded in developer mode comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FromFolder {
    /// As its manifest says; the record's `slug` is [`folder_slug`] of it.
    pub(crate) slug: String,
    pub(crate) folder: PathBuf,
    /// A change in the folder builds it again.
    pub(crate) auto_reload: bool,
    /// Builds of it installed so far, which number the next.
    pub(crate) builds: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FailedUpdate {
    pub(crate) release: Release,
    /// What the app tells the person; lists written before it was kept noted only releases
    /// that did not start.
    #[serde(default = "did_not_start")]
    pub(crate) failure: PluginUpdateFailure,
    /// The installer's own words, for the log.
    pub(crate) reason: String,
    pub(crate) at: Timestamp,
}

impl FailedUpdate {
    /// A release that would not run is installed again only when asked for; one that failed
    /// on the way, such as while downloading, is tried again at the next check.
    pub(crate) fn waits_to_be_asked(&self) -> bool {
        matches!(
            self.failure,
            PluginUpdateFailure::Start | PluginUpdateFailure::Crashed
        )
    }
}

fn did_not_start() -> PluginUpdateFailure {
    PluginUpdateFailure::Start
}

impl Record {
    /// Whether the newer release found last would not run before: it is left for the person to
    /// ask for.
    pub(crate) fn is_left_to_the_person(&self) -> bool {
        self.failed_update
            .as_ref()
            .is_some_and(|failed| failed.waits_to_be_asked() && Some(failed.release) == self.update)
    }

    /// Its name for people reading `language`, as its manifest last gave it.
    pub(crate) fn name_in(&self, language: Language) -> String {
        plugin_name(&self.names, &self.name, language).to_owned()
    }

    /// The releases whose folders are kept.
    pub(crate) fn releases(&self) -> impl Iterator<Item = Release> + '_ {
        std::iter::once(self.current)
            .chain(self.previous)
            .chain(self.pending)
    }

    /// The slug its package and manifest have: the store's, or its manifest's for a plugin
    /// loaded from a folder, which runs as another.
    pub(crate) fn package_slug(&self) -> &str {
        self.dev.as_ref().map_or(&self.slug, |dev| &dev.slug)
    }

    /// Its id and slug name only its own place on disk and in the sandbox.
    fn has_allowed_names(&self) -> bool {
        is_plugin_id(&self.id)
            && match &self.dev {
                None => is_slug(&self.slug),
                Some(dev) => is_slug(&dev.slug) && self.slug == folder_slug(&dev.slug),
            }
    }
}

/// A plugin removed in the last seven days: its data is kept to restore it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Removed {
    pub(crate) id: String,
    pub(crate) slug: String,
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) version: String,
    pub(crate) publisher: Option<String>,
    pub(crate) accounts: Vec<InstanceId>,
    pub(crate) enabled: bool,
    pub(crate) installed_at: Timestamp,
    pub(crate) removed_at: Timestamp,
    pub(crate) restorable_until: Timestamp,
}

impl Removed {
    pub(crate) fn name_in(&self, language: Language) -> String {
        plugin_name(&self.names, &self.name, language).to_owned()
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum LoadError {
    #[error("could not read the list of installed plugins")]
    Io(#[from] io::Error),
    /// Unreadable, or written by a newer version of the app.
    #[error("the list of installed plugins is damaged")]
    Damaged,
}

impl State {
    /// What `path` says; a first start has nothing installed. Records with an id or slug that
    /// could name another place on disk are dropped.
    pub(crate) fn load(path: &Path) -> Result<Self, LoadError> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut state: Self = serde_json::from_slice(&bytes).map_err(|_| LoadError::Damaged)?;
        if state.v != VERSION {
            return Err(LoadError::Damaged);
        }
        let before = (state.plugins.len(), state.removed.len());
        state.plugins.retain(Record::has_allowed_names);
        state
            .removed
            .retain(|removed| is_plugin_id(&removed.id) && is_slug(&removed.slug));
        if before != (state.plugins.len(), state.removed.len()) {
            tracing::warn!("left out installed plugins with names that are not allowed");
        }
        Ok(state)
    }

    pub(crate) fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        write_atomically(path, &json)
    }

    pub(crate) fn record(&self, id: &str) -> Option<&Record> {
        self.plugins.iter().find(|record| record.id == id)
    }

    pub(crate) fn record_mut(&mut self, id: &str) -> Option<&mut Record> {
        self.plugins.iter_mut().find(|record| record.id == id)
    }

    pub(crate) fn by_slug(&self, slug: &str) -> Option<&Record> {
        self.plugins.iter().find(|record| record.slug == slug)
    }

    /// Takes the removed plugin `id` out of the list, to install it again.
    pub(crate) fn take_removed(&mut self, id: &str) -> Option<Removed> {
        let at = self.removed.iter().position(|removed| removed.id == id)?;
        Some(self.removed.remove(at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10";

    fn record(id: &str, slug: &str) -> Record {
        let mut record = crate::plugins::install::testing::record(id, slug);
        record.previous = Some(Release::new("1.1.0", 4).unwrap());
        record
    }

    #[test]
    fn a_first_start_has_nothing_installed_and_updates_by_itself() {
        let folder = tempfile::TempDir::new().unwrap();
        let state = State::load(&folder.path().join("installed.json")).unwrap();
        assert!(state.plugins.is_empty() && state.removed.is_empty());
        assert!(state.auto_update);
    }

    #[test]
    fn reads_back_what_it_saves() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        let mut state = State::default();
        state.plugins.push(record(ID, "weather-helper"));
        state.auto_update = false;
        state.save(&path).unwrap();
        assert_eq!(State::load(&path).unwrap(), state);
    }

    #[test]
    fn a_damaged_or_newer_file_is_not_taken_for_an_empty_one() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        std::fs::write(&path, b"{").unwrap();
        assert!(matches!(State::load(&path), Err(LoadError::Damaged)));
        std::fs::write(
            &path,
            br#"{"v":2,"autoUpdate":true,"plugins":[],"removed":[]}"#,
        )
        .unwrap();
        assert!(matches!(State::load(&path), Err(LoadError::Damaged)));
    }

    #[test]
    fn reads_lists_written_before_checks_and_failures_were_kept() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        let mut old = serde_json::to_value(State::default()).unwrap();
        old.as_object_mut().unwrap().remove("checkedAt");
        let mut plugin = serde_json::to_value(record(ID, "weather-helper")).unwrap();
        plugin["failedUpdate"] = serde_json::json!({
            "release": {"version": "1.3.0", "build": 1},
            "reason": "lifecycle.start failed",
            "at": "2026-12-12T08:00:00Z"
        });
        old["plugins"] = serde_json::json!([plugin]);
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let state = State::load(&path).unwrap();
        assert_eq!(state.checked_at, None);
        let failed = state.plugins[0].failed_update.clone().unwrap();
        assert_eq!(failed.failure, PluginUpdateFailure::Start);
        assert!(failed.waits_to_be_asked());
    }

    #[test]
    fn reads_lists_written_before_names_were_kept_by_language() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        let mut state = State::default();
        let mut plugin = record(ID, "weather-helper");
        plugin.name = "天氣小幫手".to_owned();
        state.plugins.push(plugin);
        state.removed.push(Removed {
            id: ID.to_owned(),
            slug: "weather-helper".to_owned(),
            name: "天氣小幫手".to_owned(),
            names: BTreeMap::new(),
            version: "1.2.0".to_owned(),
            publisher: None,
            accounts: Vec::new(),
            enabled: true,
            installed_at: Timestamp::UNIX_EPOCH,
            removed_at: Timestamp::UNIX_EPOCH,
            restorable_until: Timestamp::UNIX_EPOCH,
        });
        let old = serde_json::to_value(&state).unwrap();
        assert!(old["plugins"][0].get("names").is_none());
        assert!(old["removed"][0].get("names").is_none());
        std::fs::write(&path, serde_json::to_vec(&old).unwrap()).unwrap();
        let loaded = State::load(&path).unwrap();
        assert_eq!(loaded, state);
        assert_eq!(loaded.plugins[0].name_in(Language::ZhCn), "天氣小幫手");
        assert_eq!(loaded.removed[0].name_in(Language::En), "天氣小幫手");

        state.plugins[0].names = [("zh-CN", "天气小帮手"), ("en", "Weather helper")]
            .into_iter()
            .map(|(language, name)| (language.to_owned(), name.to_owned()))
            .collect();
        state.save(&path).unwrap();
        let loaded = State::load(&path).unwrap();
        assert_eq!(loaded.plugins[0].name_in(Language::ZhCn), "天气小帮手");
        assert_eq!(loaded.plugins[0].name_in(Language::ZhTw), "天气小帮手");
        assert_eq!(loaded.plugins[0].name_in(Language::Ja), "天氣小幫手");
    }

    #[test]
    fn drops_records_whose_names_could_reach_elsewhere() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        let mut state = State::default();
        state.plugins.push(record("../../escape", "weather-helper"));
        state.plugins.push(record(ID, "../x"));
        state.plugins.push(record(ID, "weather-helper"));
        state.save(&path).unwrap();
        let loaded = State::load(&path).unwrap();
        assert_eq!(loaded.plugins.len(), 1);
        assert_eq!(loaded.plugins[0].slug, "weather-helper");
    }

    #[test]
    fn keeps_plugins_loaded_from_folders_only_under_their_own_slugs() {
        let folder = tempfile::TempDir::new().unwrap();
        let path = folder.path().join("installed.json");
        let from = |slug: &str| FromFolder {
            slug: slug.to_owned(),
            folder: PathBuf::from("/tmp/weather"),
            auto_reload: true,
            builds: 2,
        };
        let mut state = State::default();
        let mut loaded = record(ID, "dev--weather-helper");
        loaded.dev = Some(from("weather-helper"));
        let mut posing = record("6f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10", "weather-helper");
        posing.dev = Some(from("weather-helper"));
        let mut unmarked = record(
            "7f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10",
            "dev--weather-helper",
        );
        unmarked.dev = None;
        state.plugins = vec![loaded.clone(), posing, unmarked];
        state.save(&path).unwrap();
        let kept = State::load(&path).unwrap();
        assert_eq!(kept.plugins, [loaded]);
        assert_eq!(kept.plugins[0].package_slug(), "weather-helper");
    }

    #[test]
    fn keeps_the_folders_of_current_previous_and_pending_releases() {
        let mut one = record(ID, "weather-helper");
        one.pending = Some(Release::new("1.3.0", 1).unwrap());
        let kept: Vec<String> = one.releases().map(Release::folder).collect();
        assert_eq!(kept, ["1.2.0+1", "1.1.0+4", "1.3.0+1"]);
    }
}
