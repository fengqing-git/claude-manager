//! What accounts deleted while their disk was away left on it, and copies that moves could not take
//! from such a disk: deleted once the disk is back.
//!
//! Only the very folder that was written down goes, and only if the place is the same one, no
//! account or move uses the folder now, and it is as the account left it: another computer that
//! had the disk meanwhile may have gone on with it. Otherwise it stays, and the log says so.
//! Disks an earlier daemon had already put into the trash of a place, and did not get to erase,
//! are written down the same way.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_instance::{DiskLocation, InstanceError};
use cm_model::{DiskLocationId, InstanceId};
use cm_platform::{Count, DiskMeter};
use cm_proto::{Event, Notice, NoticeCode};
use cm_store::{DiskLeftoverRecord, DiskMoveStep, Store, StoreError};
use jiff::Timestamp;

use super::aside::{copy_folders, erase_trashed, forget, place_at, place_of};
use super::look::check_place;
use super::trash::{self, Erased, Moved, Restored, Taken};
use crate::daemon::Daemon;
use crate::disk_move;
use crate::errors::Chain;
use crate::handlers::instances::erase;

/// How long a disk that does not answer is left alone.
const HUNG_PAUSE: Duration = Duration::from_secs(10 * 60);

/// How long measuring what comes free may take.
const MEASURE_LIMIT: Duration = Duration::from_secs(10);

/// Looks for the disks that deleted accounts left something on. The trash of every place known
/// now is looked through too, once each: an earlier daemon may have ended before it was done.
pub(crate) fn follow(daemon: &Arc<Daemon>, every: Duration) {
    let daemon = Arc::clone(daemon);
    let mut follower = Follower {
        since: Timestamp::now(),
        to_tidy: daemon
            .disk_locations
            .all()
            .iter()
            .map(|location| location.id)
            .collect(),
        kept: HashSet::new(),
        hung: HashMap::new(),
    };
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = daemon.shutdown.cancelled() => break,
                _ = tick.tick() => follower.look(&daemon).await,
            }
        }
    });
}

#[derive(Debug)]
struct Follower {
    /// What was put into a trash after this is up to whoever did it.
    since: Timestamp,
    /// Places whose trash is still to be looked through.
    to_tidy: HashSet<DiskLocationId>,
    /// Folders found not to be what the account left. They are not looked at again before the
    /// next start.
    kept: HashSet<(DiskLocationId, String)>,
    /// Disks that did not answer, and when to look again.
    hung: HashMap<DiskLocationId, Instant>,
}

/// What became of a leftover.
enum Outcome {
    /// Deleted; so many bytes came free.
    Removed(u64),
    /// Nothing to tell: it was gone already, or in the trash since the account was deleted.
    Gone,
    /// An account or a move uses the folder now.
    InUse,
    Kept,
    Away,
}

impl Follower {
    async fn look(&mut self, daemon: &Daemon) {
        let Ok(mut leftovers) = daemon.store.call(unused).await else {
            return;
        };
        leftovers.retain(|leftover| {
            let is_being_erased =
                trash::is_trashed(&leftover.folder) && leftover.deleted_at >= self.since;
            !is_being_erased && !self.kept.contains(&key(leftover))
        });
        let mut places = BTreeMap::new();
        self.to_tidy
            .retain(|location| match place_of(daemon, *location) {
                Some(place) => {
                    places.insert(*location, place);
                    true
                }
                None => false,
            });
        for leftover in &leftovers {
            places.entry(leftover.location).or_insert_with(|| {
                place_of(daemon, leftover.location)
                    .unwrap_or_else(|| place_at(daemon, leftover.location, &leftover.path))
            });
        }
        for (location, place) in places {
            if !self.is_there(location, &place).await {
                continue;
            }
            if self.to_tidy.contains(&location)
                && tidy_trash(daemon, location, &place, self.since).await
            {
                self.to_tidy.remove(&location);
            }
            let here: Vec<_> = leftovers
                .iter()
                .filter(|leftover| leftover.location == location)
                .collect();
            if !here.is_empty() {
                self.clean(daemon, &place, &here).await;
            }
        }
    }

    async fn is_there(&mut self, location: DiskLocationId, place: &DiskLocation) -> bool {
        if self
            .hung
            .get(&location)
            .is_some_and(|until| Instant::now() < *until)
        {
            return false;
        }
        self.hung.remove(&location);
        match check_place(place).await {
            Ok(()) => true,
            Err(error) => {
                if is_unanswered(&error) {
                    self.hung.insert(location, Instant::now() + HUNG_PAUSE);
                }
                false
            }
        }
    }

    async fn clean(
        &mut self,
        daemon: &Daemon,
        place: &DiskLocation,
        leftovers: &[&DiskLeftoverRecord],
    ) {
        let mut accounts = Vec::<&str>::new();
        let mut freed = 0_u64;
        for leftover in leftovers {
            match remove(daemon, place, leftover).await {
                Outcome::Removed(bytes) => {
                    tracing::info!(instance = %leftover.instance, folder = %leftover.folder, bytes, "deleted what an account had left on a disk that was away");
                    if is_there_still(daemon, leftover.instance).await {
                        continue;
                    }
                    freed = freed.saturating_add(bytes);
                    if !accounts.contains(&leftover.account.as_str()) {
                        accounts.push(&leftover.account);
                    }
                }
                Outcome::Gone | Outcome::InUse => {}
                Outcome::Kept => {
                    self.kept.insert(key(leftover));
                }
                Outcome::Away => break,
            }
        }
        if !accounts.is_empty() {
            daemon.events.publish(Event::Notice(Notice {
                code: NoticeCode::DiskLeftoverRemoved,
                instance: None,
                params: BTreeMap::from([
                    ("path".to_owned(), place.root.display().to_string()),
                    ("accounts".to_owned(), accounts.join("\n")),
                    ("bytes".to_owned(), freed.to_string()),
                ]),
            }));
        }
    }
}

fn key(leftover: &DiskLeftoverRecord) -> (DiskLocationId, String) {
    (leftover.location, leftover.folder.clone())
}

/// Whether the account was not deleted: what it had left was an old copy of its disk, and people
/// are only told of deleted accounts.
async fn is_there_still(daemon: &Daemon, id: InstanceId) -> bool {
    let account = daemon.store.call(move |store| store.instance(id)).await;
    matches!(account, Ok(Some(_)))
}

fn is_unanswered(error: &InstanceError) -> bool {
    matches!(error, InstanceError::DiskLocationMissing { source, .. } if source.kind() == io::ErrorKind::TimedOut)
}

/// Deletes what `leftover` says, if it still is that. The place was there a moment ago.
async fn remove(daemon: &Daemon, place: &DiskLocation, leftover: &DiskLeftoverRecord) -> Outcome {
    if trash::is_trashed(&leftover.folder) {
        return match erase_trashed(place.clone(), leftover.clone()).await {
            Erased::Gone => {
                forget(&daemon.store, vec![leftover.clone()]).await;
                Outcome::Gone
            }
            Erased::Remains => Outcome::Kept,
            Erased::Away => Outcome::Away,
        };
    }
    let at = Timestamp::now();
    let trashed = DiskLeftoverRecord {
        folder: trash::written(&trash::name(leftover.instance, at)),
        deleted_at: at,
        ..leftover.clone()
    };
    let bytes = match put_into_trash(daemon, place, leftover, &trashed, at).await {
        Ok(moved) => measured(moved).await,
        Err(outcome) => {
            let mut settled = vec![trashed];
            if matches!(outcome, Outcome::Gone) {
                settled.push(leftover.clone());
            }
            forget(&daemon.store, settled).await;
            return outcome;
        }
    };
    forget(&daemon.store, vec![leftover.clone()]).await;
    match erase_trashed(place.clone(), trashed.clone()).await {
        Erased::Gone => {
            forget(&daemon.store, vec![trashed]).await;
            Outcome::Removed(bytes)
        }
        Erased::Remains => Outcome::Gone,
        Erased::Away => Outcome::Away,
    }
}

/// Moves what `leftover` says into the trash of `place`, written down as `trashed` before.
async fn put_into_trash(
    daemon: &Daemon,
    place: &DiskLocation,
    leftover: &DiskLeftoverRecord,
    trashed: &DiskLeftoverRecord,
    at: Timestamp,
) -> Result<Moved, Outcome> {
    // Until it is moved, no account with this id is deleted, moved or restored from a backup.
    let _settings = daemon.proxy_updates.read().await;
    let lock = daemon.instance_update_lock(leftover.instance);
    let _guard = lock.lock().await;
    let (wanted, written) = (leftover.clone(), trashed.clone());
    let is_used = daemon
        .store
        .call(move |store| {
            let is_used = is_used(store, &wanted)?;
            if !is_used {
                store.add_disk_leftovers(&[written])?;
            }
            Ok(is_used)
        })
        .await;
    if !matches!(is_used, Ok(false)) {
        return Err(Outcome::InUse);
    }
    let (place, wanted) = (place.clone(), leftover.clone());
    let taken = tokio::task::spawn_blocking(move || {
        let name = trash::name(wanted.instance, at);
        trash::take(&place, &wanted.folder, &name, |folder| {
            is_as_left(folder, &wanted)
        })
    })
    .await;
    match taken {
        Ok(Ok(Taken::Moved(moved))) => Ok(moved),
        Ok(Ok(Taken::Nothing)) => Err(Outcome::Gone),
        Ok(Ok(Taken::Away)) => Err(Outcome::Away),
        Ok(Ok(Taken::NotOurs)) => {
            tracing::warn!(instance = %leftover.instance, folder = %leftover.folder, "what an account left is not as it was when it was deleted, so it stays");
            Err(Outcome::Kept)
        }
        Ok(Err(error)) => {
            tracing::warn!(instance = %leftover.instance, folder = %leftover.folder, error = %Chain(&error), "could not delete what an account left; it stays");
            Err(Outcome::Kept)
        }
        Err(error) => {
            tracing::error!(error = %Chain(&error), "deleting what an account left failed");
            Err(Outcome::Kept)
        }
    }
}

async fn measured(moved: Moved) -> u64 {
    tokio::task::spawn_blocking(move || {
        DiskMeter::new(MEASURE_LIMIT).measure(&moved.to, Count::Private)
    })
    .await
    .unwrap_or(0)
}

/// What is left where no account and no move uses it again.
fn unused(store: &mut Store) -> Result<Vec<DiskLeftoverRecord>, StoreError> {
    let mut unused = Vec::new();
    for leftover in store.disk_leftovers()? {
        if !is_used(store, &leftover)? {
            unused.push(leftover);
        }
    }
    Ok(unused)
}

/// Whether the account is back with its disk in that place, such as from a backup, or on its way
/// there or from there.
fn is_used(store: &Store, leftover: &DiskLeftoverRecord) -> Result<bool, StoreError> {
    let (id, place) = (leftover.instance, Some(leftover.location));
    let has_disk_there = store
        .instance(id)?
        .is_some_and(|account| account.disk_location == place);
    let is_moving = store
        .disk_moves()?
        .iter()
        .any(|record| record.instance == id && (record.from == place || record.to == place));
    Ok(has_disk_there || is_moving)
}

/// Whether `folder` is what the deleted account left, untouched since. What a move left has to say
/// itself which one that was. Blocking.
fn is_as_left(folder: &Path, leftover: &DiskLeftoverRecord) -> io::Result<bool> {
    let is_expected = match leftover.move_id {
        Some(move_id) => {
            copy_folders(leftover.instance).contains(&leftover.folder)
                && disk_move::is_unused(folder, move_id)?
        }
        None => leftover.folder == leftover.instance.to_string(),
    };
    // Nobody starts from a copy without its final name: what is newer there came from the move
    // itself, on a disk that answered late.
    let [unfinished, _] = copy_folders(leftover.instance);
    let is_unfinished = leftover.move_id.is_some() && leftover.folder == unfinished;
    Ok(is_expected && (is_unfinished || !is_changed_since(folder, leftover)?))
}

/// Whether a file in `folder` was written after `leftover` was. Finder writes one of its own into
/// folders it shows. Nor does the marker of the very move that made the folder tell of any use: a
/// disk that hung may write it long after the move was given up on.
fn is_changed_since(folder: &Path, leftover: &DiskLeftoverRecord) -> io::Result<bool> {
    let is_made_by_move = match leftover.move_id {
        Some(move_id) => disk_move::is_made_by(folder, move_id)?,
        None => false,
    };
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == ".DS_Store" || (is_made_by_move && disk_move::is_marker(&name)) {
            continue;
        }
        let modified =
            Timestamp::try_from(entry.metadata()?.modified()?).map_err(io::Error::other)?;
        // As exact as it is written down.
        if modified.as_millisecond() > leftover.deleted_at.as_millisecond() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Erases what moves cut short left of accounts in the trash of `place`, and puts back what a
/// deletion that never reached the database had moved there. Folders of accounts this computer
/// does not know stay: another one that uses the place may still want them, and those of its own
/// deleted accounts are written down. Whether it got to the end.
async fn tidy_trash(
    daemon: &Daemon,
    location: DiskLocationId,
    place: &DiskLocation,
    before: Timestamp,
) -> bool {
    let listed = {
        let place = place.clone();
        tokio::task::spawn_blocking(move || trash::list(&place, before)).await
    };
    let Ok(Some(found)) = listed else {
        return false;
    };
    for (id, trashed) in found {
        match settle(daemon, location, place, id, trashed.clone()).await {
            Some(true) => {
                let _ = tokio::task::spawn_blocking(move || erase(&trashed)).await;
            }
            Some(false) => {}
            None => return false,
        }
    }
    true
}

/// Whether the disk `trashed` of the account `id` is an old copy that nobody needs. One the
/// account is without goes back, and so does the one it had before a move, as long as it can still
/// return to that. `None` when that cannot be told now.
async fn settle(
    daemon: &Daemon,
    location: DiskLocationId,
    place: &DiskLocation,
    id: InstanceId,
    trashed: PathBuf,
) -> Option<bool> {
    // No deletion, reset or restored backup is halfway while these are held.
    let _settings = daemon.proxy_updates.read().await;
    let lock = daemon.instance_update_lock(id);
    let _guard = lock.lock().await;
    let read = daemon
        .store
        .call(move |store| Ok((store.instance(id)?, store.disk_moves()?)))
        .await;
    let (account, moves) = read.ok()?;
    let Some(account) = account else {
        tracing::info!(folder = %trashed.display(), "left a disk in the trash whose account is not known");
        return Some(false);
    };
    let switched = moves
        .into_iter()
        .find(|record| record.instance == id && record.step.is_switched());
    let has_disk_here = account.disk_location == Some(location);
    let can_go_back_here = switched.as_ref().is_some_and(|record| {
        record.step == DiskMoveStep::Confirming && record.from == Some(location)
    });
    if !has_disk_here && !can_go_back_here {
        return Some(true);
    }
    // Without its record the disk is of no use to the account.
    let record = daemon.paths.instance_dir(id).join("instance.json");
    let place = place.clone();
    let restored = tokio::task::spawn_blocking(move || {
        if !record.is_file() {
            return Ok(Restored::Unclear);
        }
        trash::restore(&place, id, &trashed, |folder| match &switched {
            Some(record) if can_go_back_here => disk_move::is_original(folder, record),
            Some(record) if disk_move::is_copy_of(folder, record.move_id)? => Ok(true),
            // One that a move had a part in may be an unfinished copy.
            _ => Ok(!trash::is_marked(folder)? || disk_move::is_in_use(folder, id)?),
        })
    })
    .await
    .ok()?;
    match restored {
        Ok(Restored::Back) => {
            tracing::info!(instance = %id, "put back the Linux disk of an account that was not deleted after all");
        }
        Ok(Restored::HasOne) if has_disk_here => return Some(true),
        Ok(Restored::HasOne | Restored::Unclear) => {
            tracing::warn!(instance = %id, "a disk in the trash may be the account's; it stays there");
        }
        Err(error) => {
            tracing::warn!(instance = %id, error = %Chain(&error), "could not put an account's Linux disk back");
        }
    }
    Some(false)
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
