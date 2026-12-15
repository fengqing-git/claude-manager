//! What the installer does at every start, before anything else: reads the list of installed
//! plugins, clears away whatever an install, update or removal the computer did not see
//! through left on disk, deletes data kept long enough, and starts the plugins that are on.

use std::collections::HashSet;
use std::path::Path;
use std::time::{Duration, SystemTime};

use cm_proto::{ApiError, PluginLogLevel};

use super::layout::{COMPILED, Layout, remove_tree, sync_dir};
use super::manifest::COMPONENT;
use super::names::is_plugin_id;
use super::prepare::blocking;
use super::release::Release;
use super::service::{Installer, io_failed};
use super::state::{LoadError, Record, State};

/// How long a download stopped half way is kept to go on from.
const KEEP_DOWNLOADS: Duration = Duration::from_secs(24 * 60 * 60);

impl Installer {
    /// Reads and repairs what is installed, checks it against the blocklist kept here, then
    /// starts what should run. Until it is done the installer's methods wait.
    pub(crate) async fn recover(&self) -> Result<(), ApiError> {
        let layout = self.layout.clone();
        let state = blocking(move || repair(&layout)).await;
        let state = match state {
            Ok(state) => state,
            Err(error) => {
                self.set_ready();
                return Err(error);
            }
        };
        self.replace_state(state);
        // What the repair changed is written down before anything else changes.
        let _ = self.change(|_| ()).await;
        self.purge_expired().await;
        let records = self.read(|state| state.plugins.clone());
        for record in records.iter().filter(|record| record.purged.is_none()) {
            if !record.native {
                self.compile_again(record).await;
            }
            let loaded = match self.load(record, record.current).await {
                Ok(loaded) => loaded,
                Err(trouble) => {
                    self.note(
                        &record.id,
                        PluginLogLevel::Error,
                        format!("{} can't start: {trouble}", record.current),
                    );
                    self.set_trouble(&record.id, Some(trouble));
                    continue;
                }
            };
            self.set_loaded(&record.id, Some(loaded));
        }
        // The blocklist kept on this computer decides before anything starts, whether or not
        // a newer one can be fetched, and whoever is signed in.
        self.apply_blocklist().await;
        for record in records.iter().filter(|record| record.purged.is_none()) {
            let runs = self.runner.status(&record.id).is_some();
            if runs && record.trial && record.previous.is_some() {
                self.on_trial(&record.id, record.current);
            }
        }
        self.set_ready();
        Ok(())
    }

    /// Has the plugin host check the compiled components it will run, and those a trial may go
    /// back to: it compiles them again after an update of the app changed it, and leaves them as
    /// they are otherwise.
    async fn compile_again(&self, record: &Record) {
        let releases = [
            Some(record.current),
            record.previous.filter(|_| record.trial),
        ];
        for release in releases.into_iter().flatten() {
            let folder = self.layout.release(&record.id, release);
            let (wasm, out) = (folder.join(COMPONENT), folder.join(COMPILED));
            if let Err(reason) = self.compiler.precompile(&wasm, &out).await {
                let text = format!("could not check the compiled {release}: {reason}");
                self.note(&record.id, PluginLogLevel::Warn, text);
            }
        }
    }
}

/// Reads the list and makes the disk agree with it: no unpacking left over, no switch half
/// done, no release that no record names. A damaged list is set aside, not trusted, and then
/// nothing on disk is deleted, the plugins' data least of all.
fn repair(layout: &Layout) -> Result<State, ApiError> {
    layout
        .create()
        .map_err(|error| io_failed("could not make the plugins' folder", &error))?;
    let path = layout.state_file();
    let mut state = match State::load(&path) {
        Ok(state) => state,
        Err(LoadError::Damaged) => {
            let aside =
                path.with_extension(format!("damaged-{}", jiff::Timestamp::now().as_second()));
            tracing::error!(aside = %aside.display(), "the list of installed plugins is damaged; set aside");
            std::fs::rename(&path, &aside)
                .map_err(|error| io_failed("could not set the damaged list aside", &error))?;
            return Ok(State::default());
        }
        Err(LoadError::Io(error)) => {
            return Err(io_failed("could not read the installed plugins", &error));
        }
    };
    clear_folder(&layout.staging(), Duration::ZERO);
    clear_folder(&layout.downloads(), KEEP_DOWNLOADS);
    for record in &mut state.plugins {
        if let Some(pending) = record.pending.take() {
            tracing::warn!(plugin = %record.id, %pending, "an update the computer did not see through is given up");
        }
        if record.purged.is_some() {
            record.previous = None;
            record.trial = false;
        }
    }
    let keep: Vec<(String, HashSet<String>)> = state
        .plugins
        .iter()
        .filter(|record| record.purged.is_none())
        .map(|record| {
            (
                record.id.clone(),
                record.releases().map(Release::folder).collect(),
            )
        })
        .collect();
    let removed: HashSet<&str> = state
        .removed
        .iter()
        .map(|removed| removed.id.as_str())
        .collect();
    let entries = std::fs::read_dir(layout.root())
        .map_err(|error| io_failed("could not read the plugins' folder", &error))?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(".write-") {
            let _ = std::fs::remove_file(entry.path());
            continue;
        }
        if !is_plugin_id(&name) {
            continue;
        }
        let releases = keep
            .iter()
            .find(|(id, _)| *id == name)
            .map(|(_, releases)| releases);
        tidy_plugin(&entry.path(), releases, removed.contains(name.as_str()));
    }
    let _ = sync_dir(layout.root());
    Ok(state)
}

/// Leaves in a plugin's folder its data and the releases its record names. A folder no record
/// or removed plugin names goes too, unless it holds data.
/// What the plugin host was writing when the computer stopped: `<out>.<pid>.partial`.
fn clear_partial_compiles(release: &Path) {
    let Ok(entries) = std::fs::read_dir(release) else {
        return;
    };
    let prefix = format!("{COMPILED}.");
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) && name.ends_with(".partial") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn tidy_plugin(folder: &Path, releases: Option<&HashSet<String>>, is_removed: bool) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut has_data = false;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "data" {
            has_data = std::fs::read_dir(entry.path()).is_ok_and(|mut data| data.next().is_some());
            continue;
        }
        if releases.is_some_and(|releases| releases.contains(&name)) {
            clear_partial_compiles(&entry.path());
            continue;
        }
        if let Err(error) = remove_tree(&entry.path()) {
            tracing::warn!(%error, folder = %entry.path().display(), "could not clear away a release");
        }
    }
    if releases.is_none() && !is_removed && !has_data {
        let _ = remove_tree(folder);
    } else if releases.is_none() && !is_removed {
        tracing::warn!(folder = %folder.display(), "kept the data of a plugin that is not installed");
    }
    let _ = sync_dir(folder);
}

/// Empties `folder` of what is older than `keep`.
fn clear_folder(folder: &Path, keep: Duration) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let is_old = keep.is_zero()
            || entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .map_or(true, |modified| {
                    now.duration_since(modified).unwrap_or_default() >= keep
                });
        if is_old {
            let _ = remove_tree(&entry.path());
        }
    }
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
