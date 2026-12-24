//! What exports that were cut short left behind: copies of accounts' disks that nothing encrypts.
//! In the data folder all of it is this computer's. On another disk the folder of another
//! computer that uses the same place, or of another user of this one, looks the same and may be
//! in use. So an export that works there first notes in the data folder which one is its own, and
//! nothing without such a note ever goes.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use cm_instance::DiskLocation;
use cm_store::{DiskLocationRecord, Store};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::error::{ArchiveError, Result};
use super::files;
use crate::errors::Chain;

const FORMAT: u32 = 1;
/// Begins the name of the folder an export makes for itself; the rest is random.
const FOLDER: &str = ".cm-export-";
/// The same in the data folder of a Mac, up to 0.1.70.
const OLD_FOLDER: &str = "export-";

/// Where exports work whose account has its disk in the data folder, and where the others keep
/// their notes.
pub(super) fn staging(data: &Path) -> PathBuf {
    data.join("account-archive-export")
}

pub(super) fn folder_name(export: Uuid) -> String {
    format!("{FOLDER}{export}")
}

/// Says in the data folder where an export works on another disk: from before its folder is made
/// there until that is gone.
pub(super) struct Note {
    path: PathBuf,
    noted: Noted,
}

#[derive(Debug, Serialize, Deserialize)]
struct Noted {
    format: u32,
    export: Uuid,
    /// The folder the export made its own in.
    parent: PathBuf,
    /// The id of `parent` when that is a place for accounts' disks. It is found again by this
    /// when its disk has another path.
    place: Option<Uuid>,
}

impl Note {
    pub(super) fn write(
        staging: &Path,
        export: Uuid,
        parent: &Path,
        place: Option<Uuid>,
    ) -> Result<Self> {
        let note = Self {
            path: staging.join(format!("{export}.json")),
            noted: Noted {
                format: FORMAT,
                export,
                parent: parent.to_owned(),
                place,
            },
        };
        let mut file = files::fresh(&note.path, false)?;
        file.write_all(&serde_json::to_vec(&note.noted)?)?;
        file.sync_all()?;
        files::sync_directory(staging)?;
        Ok(note)
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        self.noted.settle(&self.noted.parent, &self.path);
    }
}

impl Noted {
    fn folder_in(&self, parent: &Path) -> PathBuf {
        parent.join(folder_name(self.export))
    }

    /// Whether `parent` is there and still the folder the export worked in.
    fn is_at(&self, parent: &Path) -> bool {
        match self.place {
            Some(id) => cm_platform::read_disk_location(parent).is_ok_and(|found| found.id == id),
            None => parent.is_dir(),
        }
    }

    /// The folder the export worked in, where it is now; `None` while its disk is away.
    fn parent_now(&self, known: &[DiskLocationRecord]) -> Option<PathBuf> {
        let known = known
            .iter()
            .find(|location| Some(location.id.as_uuid()) == self.place)
            .map(|location| PathBuf::from(&location.path));
        known
            .into_iter()
            .chain([self.parent.clone()])
            .find(|parent| self.is_at(parent))
    }

    /// Removes the note at `path` once the export's folder is gone from `parent`. Nothing is
    /// found on a disk that is away, whatever the system says about it.
    fn settle(&self, parent: &Path, path: &Path) {
        if self.is_at(parent) && is_gone(&self.folder_in(parent)) && self.is_at(parent) {
            remove_note(path);
        }
    }
}

/// Something an export left behind.
#[derive(Debug)]
enum Leftover {
    /// Its folder in the data folder.
    Here(PathBuf),
    /// The note about one that is elsewhere, and what it says.
    Elsewhere(PathBuf, Noted),
}

impl Leftover {
    /// Blocks. What cannot be reached or removed stays for the next time.
    fn clear(&self, known: &[DiskLocationRecord]) {
        match self {
            Self::Here(folder) => remove(folder),
            Self::Elsewhere(note, noted) => {
                if let Some(parent) = noted.parent_now(known) {
                    remove(&noted.folder_in(&parent));
                    noted.settle(&parent, note);
                }
            }
        }
    }

    /// Whether it takes room from an export of an account that has its disk in `place`, or in the
    /// data folder without one. Every export needs some of that folder's disk.
    fn is_in_the_way(&self, place: Option<Uuid>) -> bool {
        match self {
            Self::Here(_) => true,
            Self::Elsewhere(_, noted) => noted.place.is_some() && noted.place == place,
        }
    }
}

/// Has everything removed that exports left before the daemon started. Nothing has to wait for the
/// threads that do it.
pub(super) fn clear_at_start(store: &Store, data: &Path) -> Vec<JoinHandle<()>> {
    let found = find(&staging(data));
    if found.is_empty() {
        return Vec::new();
    }
    // Without them the places are looked for where they were.
    let known = store.disk_locations().unwrap_or_default();
    in_background(found, move |leftover| leftover.clear(&known))
}

/// Blocks. Before an export of an account that has its disk in `place`, or in the data folder
/// without one: what takes room from it goes first, and the rest meanwhile, on the threads
/// returned. No other export runs.
pub(super) fn make_room(
    staging: &Path,
    place: Option<&DiskLocation>,
    known: Vec<DiskLocationRecord>,
) -> Vec<JoinHandle<()>> {
    let place = place.map(|place| place.id);
    let (first, meanwhile): (Vec<_>, Vec<_>) = find(staging)
        .into_iter()
        .partition(|leftover| leftover.is_in_the_way(place));
    for leftover in first {
        leftover.clear(&known);
    }
    in_background(meanwhile, move |leftover| leftover.clear(&known))
}

/// Each has a thread of its own: a disk that does not answer holds up neither the others nor the
/// caller, and the daemon can end without it.
fn in_background(
    leftovers: Vec<Leftover>,
    clear: impl Fn(&Leftover) + Clone + Send + 'static,
) -> Vec<JoinHandle<()>> {
    leftovers
        .into_iter()
        .filter_map(|leftover| {
            let clear = clear.clone();
            thread::Builder::new()
                .name("export-leftovers".to_owned())
                .spawn(move || clear(&leftover))
                .ok()
        })
        .collect()
}

/// By the data folder alone: no other disk is looked at, or woken up, without a reason.
fn find(staging: &Path) -> Vec<Leftover> {
    let Ok(entries) = fs::read_dir(staging) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| recognize(entry.ok()?.path()))
        .collect()
}

fn recognize(path: PathBuf) -> Option<Leftover> {
    let name = path.file_name()?.to_str()?;
    if name.starts_with(FOLDER) || name.starts_with(OLD_FOLDER) {
        return Some(Leftover::Here(path));
    }
    if !name.ends_with(".json") {
        return None;
    }
    match serde_json::from_slice::<Noted>(&fs::read(&path).ok()?) {
        Ok(noted) if noted.format == FORMAT => Some(Leftover::Elsewhere(path, noted)),
        // Another version's.
        Ok(_) => None,
        Err(error) => {
            // Never finished, so its export had not made a folder yet.
            if !error.is_data() {
                remove_note(&path);
            }
            None
        }
    }
}

fn is_gone(path: &Path) -> bool {
    fs::symlink_metadata(path).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
}

fn remove(folder: &Path) {
    let removed = files::directory(folder).and_then(|()| {
        files::when_released(|| fs::remove_dir_all(folder)).map_err(ArchiveError::from)
    });
    match removed {
        Ok(()) => tracing::info!("removed what an account export that was cut short had left"),
        // It was never made, or someone else removed it.
        Err(_) if is_gone(folder) => {}
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not remove what an account export left behind");
        }
    }
}

fn remove_note(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(error = %Chain(&error), "could not remove the note about an account export");
    }
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
