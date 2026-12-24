//! The folders outside the data folder that hold accounts' Linux disks (`docs/data-model.md`),
//! as the running daemon knows them. A change is saved first and followed here in the same
//! step, so the accounts' runtimes and the folder rules go by what the database says.
//!
//! An account names its folder by id. A folder that is away stays known, and one that is not
//! known is never taken for the data folder: such an account fails to start instead of getting
//! a new, empty disk.
//!
//! What is away, why, and since when is in [`look`]; [`missing`] looks again until it is back
//! and has every account show it. [`mounts`] tells when a disk went or came, and wakes none.

mod away;
mod look;
mod missing;
mod mounts;
mod places;
mod ready;
mod relocate;
mod target;

pub(crate) use away::Away;
pub(crate) use missing::{follow, list, tell, tell_change, until_back};
pub(crate) use ready::check_ready;
pub(crate) use relocate::relocate;
pub(crate) use target::{check, check_room, choose};

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use cm_instance::{DiskLocation, InstanceDir};
use cm_model::{DiskLocationId, Instance, InstanceId, Profile};
use cm_platform::Paths;
use cm_proto::ApiError;
use cm_store::{DiskLocationRecord, Store, StoreError};
use tokio::sync::Mutex;

use self::look::Looks;
use self::missing::Told;
use crate::store_handle::StoreHandle;

#[derive(Debug)]
pub(crate) struct DiskLocations {
    instances: PathBuf,
    profile: Profile,
    store: StoreHandle,
    known: Arc<Known>,
    looks: Arc<Looks>,
    /// Held while a folder is chosen or pointed at again: one at a time.
    choosing: Mutex<()>,
    /// What clients know of every place. Held while they are told, so that what they hear last
    /// is the newest.
    telling: Mutex<Option<Told>>,
}

/// Oldest first, as in the database.
#[derive(Debug, Default)]
struct Known(RwLock<Vec<DiskLocationRecord>>);

impl Known {
    fn read<T>(&self, read: impl FnOnce(&[DiskLocationRecord]) -> T) -> T {
        read(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn change(&self, change: impl FnOnce(&mut Vec<DiskLocationRecord>)) {
        let mut known = self.0.write().unwrap_or_else(PoisonError::into_inner);
        change(&mut known);
        // Still under the lock, so that the newest list is the one that stays.
        name_to_file_checks(&known);
    }
}

/// Has the checks of owned files know every folder, as Windows needs for an account's Linux to
/// write to its disk there.
pub(crate) fn name_to_file_checks(known: &[DiskLocationRecord]) {
    cm_platform::set_disk_locations(
        known
            .iter()
            .map(|location| PathBuf::from(&location.path))
            .collect(),
    );
}

impl DiskLocations {
    /// `known` is what `store` holds.
    pub(crate) fn new(paths: &Paths, store: StoreHandle, known: Vec<DiskLocationRecord>) -> Self {
        let known = Arc::new(Known(RwLock::new(known)));
        Self {
            instances: paths.instances_dir(),
            profile: paths.profile(),
            store,
            looks: Arc::new(Looks::new(Arc::clone(&known))),
            known,
            choosing: Mutex::default(),
            telling: Mutex::default(),
        }
    }

    /// The folders themselves, which Linux must never see.
    pub(crate) fn roots(&self) -> Vec<PathBuf> {
        self.known.read(|known| {
            known
                .iter()
                .map(|location| PathBuf::from(&location.path))
                .collect()
        })
    }

    /// Where the account's disk is; `None` is the data folder.
    pub(crate) fn of(&self, instance: &Instance) -> Option<DiskLocation> {
        let id = instance.disk_location?;
        let root = self.record(id).map(|location| PathBuf::from(location.path));
        Some(self.located(
            id,
            root.unwrap_or_else(|| {
                tracing::error!(instance = %instance.id, location = %id, "the folder of an account's disk is not known");
                self.nowhere(id)
            }),
        ))
    }

    /// `id`, said to be at `root`.
    fn located(&self, id: DiskLocationId, root: PathBuf) -> DiskLocation {
        DiskLocation {
            id: id.as_uuid(),
            root,
            profile: self.profile,
        }
    }

    pub(crate) fn record(&self, id: DiskLocationId) -> Option<DiskLocationRecord> {
        self.known
            .read(|known| known.iter().find(|location| location.id == id).cloned())
    }

    /// A folder nothing ever makes, for a location that is not known.
    fn nowhere(&self, id: DiskLocationId) -> PathBuf {
        self.instances.join(format!("unknown-{id}"))
    }

    /// Drops `erased`, which the database no longer holds.
    pub(crate) fn forget(&self, erased: &[DiskLocationRecord]) {
        self.known.change(|known| {
            known.retain(|location| !erased.iter().any(|gone| gone.id == location.id));
        });
    }
}

/// Changing the folders. Accounts that already run learn of it from the next `sharing::sync`,
/// which `sharing::follow` makes within seconds when the caller does not.
impl DiskLocations {
    pub(crate) fn all(&self) -> Vec<DiskLocationRecord> {
        self.known.read(<[_]>::to_vec)
    }

    /// The account's folder, with its disk wherever that is.
    pub(crate) fn dir(&self, instance: &Instance) -> InstanceDir {
        self.dir_at(instance.id, self.of(instance))
    }

    /// The account's folder, as if its disk were in `location`.
    fn dir_at(&self, account: InstanceId, location: Option<DiskLocation>) -> InstanceDir {
        InstanceDir::new(&self.instances, account.as_uuid()).at(location)
    }

    pub(crate) async fn add(&self, location: DiskLocationRecord) -> Result<(), ApiError> {
        self.change(move |store, known| {
            store.add_disk_location(&location)?;
            known.change(|known| known.push(location));
            Ok(())
        })
        .await
    }

    /// The folder is at `path` now, such as on a disk with another drive letter.
    pub(crate) async fn relocate(&self, id: DiskLocationId, path: String) -> Result<(), ApiError> {
        self.change(move |store, known| {
            store.relocate_disk_location(id, &path)?;
            known.change(|known| {
                if let Some(location) = known.iter_mut().find(|location| location.id == id) {
                    location.path = path;
                }
            });
            Ok(())
        })
        .await
    }

    /// `id` is where `other` was, as when their disks traded drive letters: each has the other's
    /// path from now on.
    async fn trade(&self, id: DiskLocationId, other: DiskLocationId) -> Result<(), ApiError> {
        let aside = self.nowhere(other).display().to_string();
        self.change(move |store, known| {
            let path = |wanted: DiskLocationId| {
                known
                    .read(|known| {
                        known
                            .iter()
                            .find(|location| location.id == wanted)
                            .map(|location| location.path.clone())
                    })
                    .ok_or_else(|| StoreError::NotFound {
                        what: "disk location",
                        id: wanted.to_string(),
                    })
            };
            let (from, to) = (path(id)?, path(other)?);
            // A path belongs to one folder at a time. Cut short, `other` is only to be pointed
            // at again.
            store.relocate_disk_location(other, &aside)?;
            store.relocate_disk_location(id, &to)?;
            store.relocate_disk_location(other, &from)?;
            known.change(|known| {
                for location in known {
                    if location.id == id {
                        location.path.clone_from(&to);
                    } else if location.id == other {
                        location.path.clone_from(&from);
                    }
                }
            });
            Ok(())
        })
        .await
    }

    /// Refused while anything uses the folder ([`cm_store::Store::remove_disk_location`]).
    #[cfg_attr(not(test), expect(dead_code, reason = "no request drops a folder yet"))]
    pub(crate) async fn remove(&self, id: DiskLocationId) -> Result<(), ApiError> {
        self.change(move |store, known| {
            store.remove_disk_location(id)?;
            known.change(|known| known.retain(|location| location.id != id));
            Ok(())
        })
        .await
    }

    /// Both in one step on the store's thread: dropping the request cannot part them, and two
    /// changes are followed in the order they were saved.
    async fn change<F>(&self, change: F) -> Result<(), ApiError>
    where
        F: FnOnce(&mut Store, &Known) -> Result<(), StoreError> + Send + 'static,
    {
        let known = Arc::clone(&self.known);
        self.store.call(move |store| change(store, &known)).await
    }
}

#[cfg(test)]
#[path = "disk_locations_tests.rs"]
mod tests;
