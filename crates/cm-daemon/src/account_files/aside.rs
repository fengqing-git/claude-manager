//! Accounts' files out of the way while the database forgets the accounts.

use std::collections::{BTreeMap, HashSet};
use std::error::Error;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_instance::{DiskLocation, InstanceDir};
use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_proto::{ApiError, Event, Notice, NoticeCode};
use cm_store::{
    DiskLeftoverRecord, DiskLocationRecord, DiskMoveRecord, DiskMoveStep, Store, StoreError,
};
use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::cut_short::erase_own;
use super::look::check_place;
use super::trash::{self, Erased, Moved, Taken};
use crate::daemon::Daemon;
use crate::disk_locations::DiskLocations;
use crate::disk_move;
use crate::errors::{Chain, api, internal};
use crate::handlers::instances::move_aside;
use crate::store_handle::StoreHandle;

/// What is out of the way, and what stays on disks that are away. Whoever has one ends with
/// [`SetAside::erase`] or [`SetAside::put_back`].
#[derive(Debug, Default)]
#[must_use]
pub(crate) struct SetAside {
    /// In the trash of the data folder.
    own: Vec<Moved>,
    /// In the trash of places.
    placed: Vec<Placed>,
    leftovers: Vec<DiskLeftoverRecord>,
    /// Places found not to be there. One that hangs is not waited for again.
    away: HashSet<DiskLocationId>,
}

/// A folder in the trash of a place.
#[derive(Debug)]
struct Placed {
    moved: Moved,
    place: DiskLocation,
    /// How it stays written down until it is erased.
    record: DiskLeftoverRecord,
}

/// A folder of an account in a place.
struct Part {
    location: DiskLocationId,
    place: DiskLocation,
    folder: String,
    /// The move that left it there: as its copy or, once it switched, as the original. Without one
    /// it is the disk the account has.
    left_by: Option<DiskMoveRecord>,
}

impl SetAside {
    /// Moves the files of `instances`, which are being deleted, into the trash of the disk each is
    /// on. On failure all of them are where they were.
    pub(crate) async fn take(daemon: &Daemon, instances: &[Instance]) -> Result<Self, ApiError> {
        let moves = daemon.store.call(|store| store.disk_moves()).await?;
        let at = Timestamp::now();
        let mut aside = Self::default();
        for instance in instances {
            if let Err(error) = aside.take_account(daemon, instance, &moves, at).await {
                aside.put_back().await;
                return Err(error);
            }
        }
        Ok(aside)
    }

    async fn take_account(
        &mut self,
        daemon: &Daemon,
        instance: &Instance,
        moves: &[DiskMoveRecord],
        at: Timestamp,
    ) -> Result<(), ApiError> {
        // The disk first: cut short here, the account still has the record of having one.
        let mut stamp = at;
        for part in parts(daemon, instance, moves).await? {
            self.take_part(instance, part, stamp).await?;
            // Two of them may go into the same trash.
            stamp += SignedDuration::from_millis(1);
        }
        let from = daemon.paths.instance_dir(instance.id);
        let to = daemon.paths.trash_dir().join(trash::name(instance.id, at));
        if move_aside(from.clone(), to.clone()).await? {
            self.own.push(Moved { from, to });
        }
        Ok(())
    }

    async fn take_part(
        &mut self,
        instance: &Instance,
        part: Part,
        at: Timestamp,
    ) -> Result<(), ApiError> {
        let name = trash::name(instance.id, at);
        let is_there =
            !self.away.contains(&part.location) && check_place(&part.place).await.is_ok();
        let taken = if is_there {
            let (place, folder, name) = (part.place.clone(), part.folder.clone(), name.clone());
            let left_by = part.left_by.clone();
            tokio::task::spawn_blocking(move || {
                trash::take(&place, &folder, &name, |found| match &left_by {
                    Some(record) => is_as_left(found, record),
                    None => Ok(true),
                })
            })
            .await
            .map_err(api)?
            .map_err(|error| internal("could not move an account's Linux disk", &error))?
        } else {
            Taken::Away
        };
        match taken {
            Taken::Moved(moved) => self.placed.push(Placed {
                moved,
                record: part.left(instance, trash::written(&name), at),
                place: part.place,
            }),
            Taken::Nothing | Taken::NotOurs => {
                tracing::info!(instance = %instance.id, folder = %part.folder, ?taken, "nothing of the account to delete in its folder for disks");
            }
            // Before it copies, a move has made nothing.
            Taken::Away if part.may_be_unmade() => {
                self.away.insert(part.location);
            }
            Taken::Away => {
                self.away.insert(part.location);
                tracing::warn!(instance = %instance.id, folder = %part.folder, location = %part.location, "an account's Linux disk is away and stays for now");
                self.leftovers
                    .push(part.left(instance, part.folder.clone(), at));
            }
        }
        Ok(())
    }

    /// Runs `delete` on the database, with all that is still on the disks of places written down
    /// before it, so that nothing is forgotten if the daemon ends or a disk goes in between.
    pub(crate) async fn delete_rows<T: Send + 'static>(
        &self,
        daemon: &Daemon,
        delete: impl FnOnce(&mut Store) -> Result<T, StoreError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let placed = self.placed.iter().map(|placed| &placed.record);
        let written: Vec<_> = self.leftovers.iter().chain(placed).cloned().collect();
        daemon
            .store
            .call(move |store| {
                if written.is_empty() {
                    return delete(store);
                }
                store.add_disk_leftovers(&written)?;
                let deleted = delete(store);
                if deleted.is_err()
                    && let Err(error) = store.remove_disk_leftovers(&written)
                {
                    tracing::warn!(error = %Chain(&error), "could not forget what a failed deletion would have left");
                }
                deleted
            })
            .await
    }

    /// Everything back to where it was: the accounts stay. The next daemon tries again with what
    /// this one cannot put back.
    pub(crate) async fn put_back(self) {
        let placed = self.placed.into_iter().map(|placed| placed.moved);
        for Moved { from, to } in self.own.into_iter().chain(placed) {
            let failure = match move_aside(to, from.clone()).await {
                Ok(true) => continue,
                Ok(false) => "it is gone".to_owned(),
                Err(error) => error.message,
            };
            tracing::error!(path = %from.display(), failure, "could not put an account's files back");
        }
    }

    /// Erases what is out of the way, in the background, and says what stays. The folders of
    /// `forgotten`, places nothing uses any more, go too once they are empty.
    pub(crate) fn erase(self, daemon: &Daemon, forgotten: &[DiskLocationRecord]) {
        self.tell(daemon);
        let forgotten: Vec<DiskLocation> = forgotten
            .iter()
            .map(|location| place_at(daemon, location.id, &location.path))
            .collect();
        let (store, locations) = (daemon.store.clone(), Arc::clone(&daemon.disk_locations));
        tokio::spawn(async move {
            let own = self
                .own
                .into_iter()
                .map(|moved| tokio::task::spawn_blocking(move || erase_own(&moved.to)));
            let placed = self
                .placed
                .into_iter()
                .map(|placed| erase_placed(&store, placed));
            tokio::join!(
                futures::future::join_all(own),
                futures::future::join_all(placed)
            );
            for place in forgotten {
                remove_if_unused(&locations, place).await;
            }
        });
    }

    fn tell(&self, daemon: &Daemon) {
        let mut places = BTreeMap::<&str, Vec<&str>>::new();
        for leftover in &self.leftovers {
            let accounts = places.entry(&leftover.path).or_default();
            if !accounts.contains(&leftover.account.as_str()) {
                accounts.push(&leftover.account);
            }
        }
        for (path, accounts) in places {
            daemon.events.publish(Event::Notice(Notice {
                code: NoticeCode::DiskLeftover,
                instance: None,
                params: BTreeMap::from([
                    ("path".to_owned(), path.to_owned()),
                    ("accounts".to_owned(), accounts.join("\n")),
                ]),
            }));
        }
    }
}

/// What is cut short, such as by a disk that goes away, stays written down.
async fn erase_placed(store: &StoreHandle, placed: Placed) {
    let Placed { place, record, .. } = placed;
    if erase_trashed(place, record.clone()).await == Erased::Gone {
        forget(store, vec![record]).await;
    }
}

/// Erases what `record` says is in the trash of `place`.
pub(super) async fn erase_trashed(place: DiskLocation, record: DiskLeftoverRecord) -> Erased {
    let account = record.instance;
    let erased = tokio::task::spawn_blocking(move || {
        trash::erase_written(&place, record.instance, &record.folder)
    })
    .await
    .unwrap_or(Erased::Remains);
    if erased != Erased::Gone {
        tracing::warn!(instance = %account, ?erased, "a deleted account's Linux disk is not erased yet");
    }
    erased
}

pub(super) async fn forget(store: &StoreHandle, records: Vec<DiskLeftoverRecord>) {
    let forgotten = store
        .call(move |store| store.remove_disk_leftovers(&records))
        .await;
    if let Err(error) = forgotten {
        tracing::warn!(code = %error.code, "could not forget what a deleted account had left");
    }
}

impl Part {
    /// How `folder` of this place is written down once `instance` is deleted.
    fn left(&self, instance: &Instance, folder: String, at: Timestamp) -> DiskLeftoverRecord {
        DiskLeftoverRecord {
            location: self.location,
            folder,
            instance: instance.id,
            move_id: self.move_id(),
            path: self.place.root.to_string_lossy().into_owned(),
            account: instance.name.to_string(),
            deleted_at: at,
        }
    }

    fn move_id(&self) -> Option<Uuid> {
        self.left_by.as_ref().map(|record| record.move_id)
    }

    fn may_be_unmade(&self) -> bool {
        self.left_by.as_ref().is_some_and(|record| {
            matches!(record.step, DiskMoveStep::Holding | DiskMoveStep::Checking)
        })
    }
}

/// The folders of `instance` in places, by what the database says. Those in the data folder go
/// with the account's own folder.
async fn parts(
    daemon: &Daemon,
    instance: &Instance,
    moves: &[DiskMoveRecord],
) -> Result<Vec<Part>, ApiError> {
    let mut parts = Vec::new();
    let dir = daemon.disk_locations.dir(instance);
    if let (Some(location), Some(place)) = (instance.disk_location, dir.location().cloned()) {
        if is_made_here(dir.clone()).await? {
            parts.push(Part {
                location,
                place,
                folder: instance.id.to_string(),
                left_by: None,
            });
        } else {
            tracing::info!(instance = %instance.id, "the account never had a Linux disk");
        }
    }
    let status = daemon.instances.status(instance.id);
    let is_used_elsewhere = status.old_disk.is_some_and(|old| old.is_used_elsewhere);
    for record in moves.iter().filter(|record| record.instance == instance.id) {
        let Some((location, folders)) = other_copy(record) else {
            continue;
        };
        // It is another computer's by now: nothing of it is to go, now or later.
        if record.step.is_switched() && is_used_elsewhere {
            continue;
        }
        let Some(place) = place_of(daemon, location) else {
            continue;
        };
        if record.step.is_switched()
            && !had_files(record, dir.clone().at(Some(place.clone()))).await?
        {
            continue;
        }
        parts.extend(folders.into_iter().map(|folder| Part {
            location,
            place: place.clone(),
            folder,
            left_by: Some(record.clone()),
        }));
    }
    Ok(parts)
}

/// Whether `folder` is still as the move `record` left it. Blocking. Another computer that has the
/// account too may have gone on with it, and what that one wrote is nowhere else.
fn is_as_left(folder: &Path, record: &DiskMoveRecord) -> io::Result<bool> {
    let is_as_left = if record.step.is_switched() {
        disk_move::is_original(folder, record)
    } else {
        disk_move::is_copy_of(folder, record.move_id)
    };
    match is_as_left {
        // Something is in there that no account's Linux has.
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(false),
        is_as_left => is_as_left,
    }
}

async fn is_made_here(dir: InstanceDir) -> Result<bool, ApiError> {
    found(move || dir.is_made_here()).await
}

/// Whether the account had files in `dir`, where it was before the switched move `record`. One
/// without a disk left parts of a Linux at most, and a folder with its name there may be another
/// computer's.
async fn had_files(record: &DiskMoveRecord, dir: InstanceDir) -> Result<bool, ApiError> {
    if record.total_bytes.is_some() {
        return Ok(true);
    }
    found(move || dir.is_half_made()).await
}

async fn found<E: Error + Send + 'static>(
    look: impl FnOnce() -> Result<bool, E> + Send + 'static,
) -> Result<bool, ApiError> {
    tokio::task::spawn_blocking(look)
        .await
        .map_err(api)?
        .map_err(|error| internal("could not look for an account's record", &error))
}

/// The place where the move `record` has files of its account that are not the account's disk,
/// and what their folder may be called. `None` when that is the data folder.
pub(crate) fn other_copy(record: &DiskMoveRecord) -> Option<(DiskLocationId, Vec<String>)> {
    if record.step.is_switched() {
        Some((record.from?, vec![record.instance.to_string()]))
    } else {
        Some((record.to?, copy_folders(record.instance).to_vec()))
    }
}

/// What a move may have called its copy in the place it went to: the first name while it was
/// copying, and the second from just before the account got it, also if that went back since.
pub(super) fn copy_folders(account: InstanceId) -> [String; 2] {
    [format!(".moving-{account}"), account.to_string()]
}

/// The place `location`, where it is by now.
pub(super) fn place_of(daemon: &Daemon, location: DiskLocationId) -> Option<DiskLocation> {
    daemon
        .disk_locations
        .all()
        .into_iter()
        .find(|known| known.id == location)
        .map(|known| place_at(daemon, location, &known.path))
}

pub(super) fn place_at(daemon: &Daemon, location: DiskLocationId, path: &str) -> DiskLocation {
    DiskLocation {
        id: location.as_uuid(),
        root: PathBuf::from(path),
        profile: daemon.profile(),
    }
}

/// Removes the folder of `place` if it is empty. Erasing may have taken a while, and it may have
/// been chosen again meanwhile.
async fn remove_if_unused(locations: &DiskLocations, place: DiskLocation) {
    if check_place(&place).await.is_ok() && locations.record(place.id.into()).is_none() {
        let _ = tokio::task::spawn_blocking(move || trash::remove_empty_place(&place)).await;
    }
}
