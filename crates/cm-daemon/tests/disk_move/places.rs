//! Where the disk of "Work" can be, and what holds of its files at every moment
//! (`docs/data-model.md`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_instance::testing::write_location_marker;
use cm_model::{DiskLocationId, InstanceId, Profile};
use cm_platform::{DiskFolderRules, Paths, prepare_disk_location};
use cm_store::{DiskLocationRecord, DiskMoveRecord, DiskMoveStep, Store};
use tempfile::TempDir;
use uuid::Uuid;

use super::files::{Contents, Stamps, contents, marked, stamps, write_as_linux};
use crate::common::canonical;

/// Stands in for an external disk with the folder for accounts' Linux on it, which the app made.
pub struct Disk {
    /// Holds the mounted disk, or it while it is away under another name.
    _computer: TempDir,
    pub mounted: PathBuf,
    away: PathBuf,
    pub location: DiskLocationRecord,
}

impl Disk {
    pub fn new() -> Self {
        let computer = TempDir::new().unwrap();
        let volumes = canonical(computer.path());
        let mounted = volumes.join("Disk");
        fs::create_dir(&mounted).unwrap();
        let rules = DiskFolderRules {
            profile: Profile::Dev,
            own: Vec::new(),
            shared: Vec::new(),
            needed_bytes: None,
        };
        let made = prepare_disk_location(&mounted, &rules).unwrap();
        Self {
            _computer: computer,
            away: volumes.join("not connected"),
            mounted,
            location: DiskLocationRecord {
                id: made.id.into(),
                path: made.root.to_str().unwrap().to_owned(),
                created_at: jiff::Timestamp::now(),
            },
        }
    }

    pub fn folder(&self) -> &Path {
        Path::new(&self.location.path)
    }

    pub fn is_connected(&self) -> bool {
        self.mounted.exists()
    }

    pub fn disconnect(&self) {
        fs::rename(&self.mounted, &self.away).unwrap();
    }

    pub fn connect(&self) {
        assert!(!self.is_connected(), "something was made where it was");
        fs::rename(&self.away, &self.mounted).unwrap();
    }

    /// From now on the folder says that it is another one, as when another disk got this one's
    /// name.
    pub fn becomes_another(&self) {
        self.says_it_is(Uuid::new_v4().into());
    }

    pub fn becomes_itself_again(&self) {
        self.says_it_is(self.location.id);
    }

    fn says_it_is(&self, id: DiskLocationId) {
        let marker = serde_json::json!({"format": 1, "id": id, "profile": Profile::Dev});
        write_location_marker(self.folder(), &marker.to_string());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The data folder.
    Data,
    Disk(usize),
}

pub const DATA: Place = Place::Data;
pub const FIRST: Place = Place::Disk(0);
pub const SECOND: Place = Place::Disk(1);
pub const PLACES: [Place; 3] = [DATA, FIRST, SECOND];

/// The account's folders in all places, whether a daemon runs or not.
pub struct Places {
    pub paths: Paths,
    pub id: InstanceId,
    pub disks: [Disk; 2],
    /// What Linux wrote. Nothing but Linux changes it.
    pub kept: Contents,
    /// What its disk held earlier.
    pub earlier: Vec<Contents>,
}

impl Places {
    pub fn store(&self) -> Store {
        Store::open(&self.paths.state_db()).unwrap()
    }

    /// Changes the database behind the daemon's back.
    pub fn change_database(&self, sql: &str) {
        let connection = rusqlite::Connection::open(self.paths.state_db()).unwrap();
        connection.busy_timeout(Duration::from_secs(5)).unwrap();
        connection.execute_batch(sql).unwrap();
    }

    /// Where the database says the account's disk is.
    pub fn in_use(&self) -> Place {
        let account = self.store().instance(self.id).unwrap().unwrap();
        self.place_of(account.disk_location)
    }

    pub fn place_of(&self, location: Option<DiskLocationId>) -> Place {
        let Some(location) = location else {
            return Place::Data;
        };
        let is_here = |disk: &Disk| disk.location.id == location;
        Place::Disk(self.disks.iter().position(is_here).unwrap())
    }

    /// The account's move that is not over.
    pub fn record(&self) -> Option<DiskMoveRecord> {
        let moves = self.store().disk_moves().unwrap();
        moves.into_iter().find(|record| record.instance == self.id)
    }

    /// The folder that the account's folder in `place` is in.
    pub fn root(&self, place: Place) -> PathBuf {
        match place {
            Place::Data => self.paths.instance_dir(self.id),
            Place::Disk(index) => self.disks[index].folder().to_owned(),
        }
    }

    /// The account's folder in `place`.
    pub fn folder(&self, place: Place) -> PathBuf {
        match place {
            Place::Data => self.root(place).join("vm"),
            Place::Disk(_) => self.root(place).join(self.id.to_string()),
        }
    }

    /// Where a copy is made there.
    pub fn staging(&self, place: Place) -> PathBuf {
        match place {
            Place::Data => self.root(place).join(".moving-vm"),
            Place::Disk(_) => self.root(place).join(format!(".moving-{}", self.id)),
        }
    }

    pub fn trash(&self, place: Place) -> PathBuf {
        match place {
            Place::Data => self.paths.trash_dir(),
            Place::Disk(_) => self.root(place).join(".trash"),
        }
    }

    pub fn is_connected(&self, place: Place) -> bool {
        match place {
            Place::Data => true,
            Place::Disk(index) => self.disks[index].is_connected(),
        }
    }

    /// See [`stamps`].
    pub fn stamps(&self, place: Place) -> Stamps {
        stamps(&self.folder(place))
    }

    /// Linux writes to its disk, something else for every `byte`.
    pub fn linux_writes(&mut self, byte: u8) {
        let folder = self.folder(self.in_use());
        write_as_linux(&folder, byte);
        let earlier = std::mem::replace(&mut self.kept, contents(&folder));
        // Before that it had no Linux.
        if !earlier.is_empty() {
            self.earlier.push(earlier);
        }
    }

    /// The disk the database names is there with everything Linux wrote, and nothing says of it
    /// that it could go. Until Linux started from it, so is the one the account had before.
    pub fn check(&self) {
        let in_use = self.in_use();
        if self.is_connected(in_use) {
            let folder = self.folder(in_use);
            self.assert_whole(&folder);
            let state = marked(&folder);
            assert!(
                matches!(state.as_deref(), None | Some("current")),
                "{} says that it is {state:?}",
                folder.display()
            );
        }
        if let Some(record) = self.record()
            && record.step == DiskMoveStep::Confirming
        {
            let before = self.place_of(record.from);
            if self.is_connected(before) {
                self.assert_whole(&self.folder(before));
            }
        }
    }

    fn assert_whole(&self, folder: &Path) {
        assert_eq!(contents(folder), self.kept, "{}", folder.display());
    }

    /// [`Self::check`] while no daemon runs. A folder is never deleted under the name of a disk:
    /// what has such a name is whole.
    pub fn check_all(&self) {
        self.check();
        for folder in PLACES.map(|place| self.folder(place)) {
            if folder.exists() {
                let found = contents(&folder);
                assert!(
                    found == self.kept || self.earlier.contains(&found),
                    "{} is not whole: {found:?}",
                    folder.display()
                );
            }
        }
    }

    /// What moves have left anywhere, for people to read.
    pub fn left(&self) -> Vec<String> {
        let store = self.store();
        let in_use = self.in_use();
        let mut folders = vec![self.folder(in_use).join(".cm-move.json")];
        for place in PLACES {
            folders.push(self.staging(place));
            folders.extend((place != in_use).then(|| self.folder(place)));
            let trashed = fs::read_dir(self.trash(place)).into_iter().flatten();
            folders.extend(trashed.flatten().map(|entry| entry.path()));
        }
        folders.retain(|folder| folder.exists());
        let folders = folders.iter().map(|folder| folder.display().to_string());
        let moves = store.disk_moves().unwrap();
        let leftovers = store.disk_leftovers().unwrap();
        folders
            .chain(moves.iter().map(|record| format!("{record:?}")))
            .chain(leftovers.iter().map(|record| format!("{record:?}")))
            .collect()
    }
}
