//! What a move leaves: deleting it once nothing needs it, and finishing at the start of the
//! daemon what the last one could not.
//!
//! A folder only goes when the move's record says that it is not the account's disk any more,
//! and the disk the database names is there and whole. It gets another name in the trash first.
//! In a place that other computers may use too, a folder without a record here stays: it may be
//! theirs. When a record ends before its files could be reached, they are written down for
//! `crate::account_files` to delete.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_proto::{ApiError, InstanceState, OldDisk};
use cm_store::{DiskLeftoverRecord, DiskMoveRecord, DiskMoveStep};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::back::WENT_BACK;
use super::gate::{Gates, MovePoint};
use super::late::{Permit, REMOVING_LIMIT, changing, outlast, taking};
use super::marker::{self, Marker, State};
use super::place::{Place, is_folder, is_taken, marker_in};
use super::{
    ANSWER_LIMIT, answers, away, blocking, files, follow_database, in_progress, in_time,
    read_instance, record_of, record_of_move, tell_later, within,
};
use crate::daemon::Daemon;
use crate::disk_locations;
use crate::errors::{Chain, internal};
use crate::folder_move::rename_when_free;

/// Before looking again for a place that was away.
const PAUSE: Duration = Duration::from_secs(5);
/// How much longer to wait for a measurement stuck in one slow file system call.
const GRACE: Duration = Duration::from_secs(2);
/// Why a move that an earlier daemon did not finish ended.
pub(super) const INTERRUPTED: &str = "interrupted";

/// Why files stay for now.
#[derive(Debug)]
pub(super) enum Kept {
    /// The place with this id is away; it goes on once that is back.
    Away(DiskLocationId),
    /// Work that the move gave up on may still change them; it goes on once that ends, when this
    /// is cancelled.
    InWork(CancellationToken),
    /// The next start of the daemon tries again.
    Failed(io::Error),
    /// The disk in this folder is not the one the move left, or was used since: another computer
    /// may have written to it, so nobody deletes it here.
    NotOurs(PathBuf),
    /// The daemon ends.
    Shutdown,
}

impl Kept {
    /// Blocks.
    fn at(place: &Place, error: io::Error) -> Self {
        match place.id() {
            Some(id) if place.check().is_err() => Self::Away(id),
            _ => Self::Failed(error),
        }
    }

    pub(super) fn log(&self, instance: InstanceId) {
        match self {
            Self::Away(location) => {
                tracing::info!(%instance, %location, "files of a disk move stay until their place is back");
            }
            Self::InWork(_) => {
                tracing::info!(%instance, "files of a disk move stay until their disk answers");
            }
            Self::Failed(error) => {
                tracing::warn!(%instance, error = %Chain(error), "files of a disk move stay");
            }
            Self::NotOurs(folder) => {
                tracing::warn!(%instance, folder = %folder.display(), "a disk that is not as the account's move left it stays");
            }
            Self::Shutdown => {}
        }
    }
}

impl From<io::Error> for Kept {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

impl From<ApiError> for Kept {
    fn from(error: ApiError) -> Self {
        Self::Failed(io::Error::other(error.message))
    }
}

/// Erases folders that are in the trash already.
pub(super) async fn erase(gates: Gates, trashed: Vec<PathBuf>) {
    if trashed.is_empty() {
        return;
    }
    let erased = blocking(move || {
        for folder in &trashed {
            files::erase(folder, || gates.pass_blocking(MovePoint::Erasing))?;
        }
        Ok::<_, io::Error>(())
    });
    if let Err(error) = erased.await {
        tracing::warn!(error = %Chain(&error), "could not erase the files of a disk move");
    }
}

/// What the move `record` left where it was going, which the account's disk is not. Blocks.
/// Answers what to erase. A copy that another computer used since stays for good.
fn take_copy(to: &Place, record: &DiskMoveRecord, permit: &Permit) -> Result<Vec<PathBuf>, Kept> {
    let taken = (|| {
        to.check()?;
        let mut trashed = Vec::new();
        let (staging, home) = (to.staging(), to.home());
        if is_copy(&staging, record)? || is_empty(&staging)? {
            permit.ask_at(MovePoint::Discarding)?;
            trashed.push(to.discard(&staging)?);
        }
        if is_needless(&home, to, record)? {
            permit.ask_at(MovePoint::Discarding)?;
            trashed.push(to.discard(&home)?);
        } else if is_folder(&home)? {
            Kept::NotOurs(home).log(to.account());
        }
        Ok(trashed)
    })();
    taken.map_err(|error| Kept::at(to, error))
}

/// Whether the marker in `folder` says that the move `record` made it. Blocks.
fn is_copy(folder: &Path, record: &DiskMoveRecord) -> io::Result<bool> {
    let marker = marker_in(folder)?;
    Ok(marker.is_some_and(|marker| is_of(&marker, record.instance, record.move_id)))
}

/// Whether nobody needs the copy in `folder` that the move `record` made in `to`. Blocks. Only
/// the data folder is this computer's alone.
fn is_needless(folder: &Path, to: &Place, record: &DiskMoveRecord) -> io::Result<bool> {
    Ok(is_copy(folder, record)? && (to.id().is_none() || is_unused_copy(folder, record)?))
}

/// Whether `folder` holds the copy that the move `record` made and the account does not use, and
/// no other computer used it since. Blocks.
pub(crate) fn is_unused_copy(folder: &Path, record: &DiskMoveRecord) -> io::Result<bool> {
    // Linux may have started from it here before the account went back.
    if record.error.as_deref() == Some(WENT_BACK) {
        marker::is_copy_of(folder, record.move_id)
    } else {
        marker::is_unused(folder, record.move_id)
    }
}

/// What earlier moves left in the data folder without a record. Blocks. The caller made sure that
/// the disk the database names is whole and is none of `folders`.
fn take_stale(data: &Place, folders: &[PathBuf], permit: &Permit) -> io::Result<Vec<PathBuf>> {
    let mut trashed = Vec::new();
    for folder in folders {
        let is_stale = match marker_in(folder)? {
            Some(marker) if marker.account != data.account() => false,
            Some(marker) => marker.state != State::Left || marker::is_untouched(folder)?,
            None => *folder == data.staging() && is_empty(folder)?,
        };
        if is_stale {
            permit.ask()?;
            trashed.push(data.discard(folder)?);
        }
    }
    Ok(trashed)
}

/// Makes way in the data folder for the disk of an account that has it elsewhere, in `here`.
/// Blocks.
pub(super) fn clear_data_folder(
    data: &Place,
    here: &Place,
    permit: &Permit,
) -> io::Result<Vec<PathBuf>> {
    if here.id().is_none() || data.id().is_some() {
        return Ok(Vec::new());
    }
    if !here.is_created()? {
        return take_stale(data, &[data.staging()], permit);
    }
    here.holds_disk()?;
    // A move left the very disk the database names: then the database is an older one, and the
    // newer disk may be here.
    if marker_in(&here.home())?.is_some_and(|marker| marker.state == State::Left) {
        tracing::warn!(instance = %data.account(), "the account's disk was left by a move; the data folder stays as it is");
        return Ok(Vec::new());
    }
    take_stale(data, &[data.staging(), data.home()], permit)
}

/// The original, once Linux started from the copy. Blocks. `data` is the data folder.
fn take_original(
    data: &Path,
    record: &DiskMoveRecord,
    from: &Place,
    to: &Place,
    permit: &Permit,
) -> Result<Option<PathBuf>, Kept> {
    if record.total_bytes.is_none() {
        return take_parts(from, permit).map_err(|error| Kept::at(from, error));
    }
    let (old, new) = (from.home(), to.home());
    to.holds_disk().map_err(|error| Kept::at(to, error))?;
    let is_there = from.check().and_then(|()| is_folder(&old));
    if !is_there.map_err(|error| Kept::at(from, error))? {
        return Ok(None);
    }
    if !is_original(&old, record).map_err(|error| Kept::at(from, error))? {
        return Err(Kept::NotOurs(old));
    }
    files::check_replacement(&new, &old).map_err(|error| Kept::at(to, error))?;
    // A power cut must not take away the copy's content, its name, or the switch in the database
    // once the original is gone.
    files::flush_files(&new)
        .and_then(|()| files::flush_folder(to.parent()))
        .map_err(|error| Kept::at(to, error))?;
    flush_database(data)?;
    let trashed = permit
        .ask_at(MovePoint::Discarding)
        .and_then(|()| from.discard(&old))
        .map_err(|error| Kept::at(from, error))?;
    permit.made(MovePoint::Discarded);
    Ok(Some(trashed))
}

/// Whether `folder`, where the account's disk was before the switched move `record`, holds that
/// disk as it was then. Blocks. Another computer that has the account too may have used it since,
/// or made its own there: what is newer than the move is not in the copy.
pub(crate) fn is_original(folder: &Path, record: &DiskMoveRecord) -> io::Result<bool> {
    let marker = marker_in(folder)?;
    if marker.is_some_and(|marker| is_of(&marker, record.instance, record.move_id)) {
        return marker::is_untouched(folder);
    }
    // It could not be marked. Only the data folder is this computer's alone, so there it may say
    // that an earlier move of the account made it.
    let may_be_ours =
        marker.is_none_or(|marker| record.from.is_none() && marker.account == record.instance);
    // The database keeps whole milliseconds.
    let began = SystemTime::from(record.started_at) + Duration::from_millis(1);
    Ok(may_be_ours && files::is_untouched_since(folder, began)?)
}

/// What the move of `record` left, once Linux started from the copy. `away` is the place that is
/// in, if it is away. Blocks.
fn take_left(
    data: &Path,
    record: &DiskMoveRecord,
    from: &Place,
    to: &Place,
    away: Option<DiskLocationId>,
    permit: &Permit,
) -> Result<Option<PathBuf>, Kept> {
    // The copy is simply the account's disk by now, and older records must not say otherwise.
    to.holds_disk()
        .and_then(|()| permit.ask())
        .and_then(|()| marker::remove(&to.home()))
        .map_err(|error| Kept::at(to, error))?;
    match away {
        Some(location) => Err(Kept::Away(location)),
        None => take_original(data, record, from, to, permit),
    }
}

/// Parts of a Linux whose making broke off in `from`. An account without a disk leaves nothing
/// else: a folder with its name in a place on another disk may be another computer's, which has
/// an account with the same id after restoring the same backup. Blocks.
fn take_parts(from: &Place, permit: &Permit) -> io::Result<Option<PathBuf>> {
    if !from.is_half_made()? {
        return Ok(None);
    }
    from.check()?;
    let home = from.home();
    if is_folder(&home)? {
        permit.ask_at(MovePoint::Discarding)?;
        from.discard(&home).map(Some)
    } else {
        Ok(None)
    }
}

/// Ends the move of an account without a disk after the switch: only where its disk will be made
/// changed. The caller holds the account's update lock.
pub(super) async fn end_empty(
    daemon: &Arc<Daemon>,
    move_id: Uuid,
    from: Place,
) -> Result<(), ApiError> {
    let id = from.account();
    let Some(record) = record_of_move(&daemon.store, id, move_id).await? else {
        return Ok(());
    };
    let place = from.clone();
    let parts = taking(
        daemon,
        &place,
        ANSWER_LIMIT,
        move |permit| Ok(take_parts(&from, permit)?.into_iter().collect()),
        move |folder| is_original(folder, &record),
    );
    let parts = parts.await.unwrap_or_else(|kept| {
        tracing::warn!(instance = %id, ?kept, "parts of an account's Linux stay where they are");
        Vec::new()
    });
    daemon.disk_moves.spawn(erase(Gates::of(daemon), parts));
    forget(daemon, id, move_id).await
}

/// The database hands every change to the drive. On a Mac the drive may still have it only in
/// its own cache, which flushing any folder there empties; Windows waits for it each time.
fn flush_database(data: &Path) -> io::Result<()> {
    files::flush_folder(data)
}

/// The database names another disk for the account by now, and a power cut must not take that
/// back once Linux has written to it.
pub(super) async fn flush_switch(daemon: &Daemon, id: InstanceId) {
    let data = daemon.paths.data_dir().to_owned();
    if let Err(error) = blocking(move || flush_database(&data)).await {
        tracing::warn!(instance = %id, error = %Chain(&error), "which disk an account uses may not be on the drive yet");
    }
}

fn is_of(marker: &Marker, account: InstanceId, move_id: Uuid) -> bool {
    marker.account == account && marker.move_id == move_id
}

/// Whether a folder for copying holds nothing but a marker that was being written: the
/// computer lost power right after the folder was made.
fn is_empty(folder: &Path) -> io::Result<bool> {
    if !is_folder(folder)? || marker_in(folder)?.is_some() {
        return Ok(false);
    }
    for entry in std::fs::read_dir(folder)? {
        if !marker::is_marker(&entry?.file_name()) {
            tracing::warn!(folder = %folder.display(), "a folder of an unknown disk move stays");
            return Ok(false);
        }
    }
    Ok(true)
}

fn places(daemon: &Daemon, instance: &Instance, record: &DiskMoveRecord) -> (Place, Place) {
    (
        Place::of(daemon, instance, record.from),
        Place::of(daemon, instance, record.to),
    )
}

/// The id of `place` if it is away. No account must wait for a disk that does not answer.
async fn missing(place: &Place) -> Option<DiskLocationId> {
    match place.id() {
        Some(location) if !answers(place).await => Some(location),
        _ => None,
    }
}

/// Says in the account's folder at `place` what it is now; the caller holds the account's update
/// lock. When that fails, the move's record still tells the copy from the original.
pub(super) async fn mark(daemon: &Arc<Daemon>, place: &Place, marker: Marker) {
    let place = place.clone();
    let write = move |permit: &Permit| {
        place.check()?;
        if is_folder(&place.home())? {
            permit.ask()?;
            marker::write(&place.home(), &marker)?;
        }
        Ok(())
    };
    let marked = changing(daemon, marker.account, ANSWER_LIMIT, write, |()| async {});
    if let Err(kept) = marked.await {
        tracing::warn!(instance = %marker.account, state = ?marker.state, ?kept, "could not mark a folder of a disk move");
    }
}

/// After a move that ended before the switch: the copy goes, the account keeps its disk.
pub(super) async fn undo(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid, why: &str) {
    if let Err(kept) = remove_copy(daemon, id, move_id, why).await {
        kept.log(id);
        remove_copy_later(daemon, id, move_id, why.to_owned(), kept);
    }
}

/// [`undo`] by itself in the background.
pub(super) fn undo_later(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid, why: &str) {
    let (owned, why) = (Arc::clone(daemon), why.to_owned());
    daemon
        .disk_moves
        .spawn(async move { undo(&owned, id, move_id, &why).await });
}

/// Saves why a move ended whose copy stays for now: clients hear of that end, and the next daemon
/// is not to tell them that the move was not finished.
pub(super) async fn note_end(daemon: &Daemon, id: InstanceId, move_id: Uuid, why: &str) {
    let record = match record_of_move(&daemon.store, id, move_id).await {
        Ok(Some(record)) if record.error.is_none() && !record.step.is_switched() => record,
        _ => return,
    };
    // Maybe nobody hears of it any more.
    if daemon.shutdown.is_cancelled() {
        return;
    }
    let (step, total, why) = (record.step, record.total_bytes, why.to_owned());
    let noted = daemon
        .store
        .call(move |store| store.save_disk_move(id, move_id, step, total, Some(&why)))
        .await;
    if let Err(error) = noted
        && !matches!(record_of_move(&daemon.store, id, move_id).await, Ok(None))
    {
        tracing::warn!(instance = %id, code = %error.code, "could not save why a disk move ended");
    }
}

/// [`note_end`] of a move that an earlier daemon did not finish, once a client was told so.
fn note_once_told(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid) {
    let owned = Arc::clone(daemon);
    daemon.disk_moves.spawn(async move {
        tokio::select! {
            () = owned.disk_moves.told.cancelled() => {}
            () = owned.shutdown.cancelled() => return,
        }
        note_end(&owned, id, move_id, INTERRUPTED).await;
    });
}

/// Deletes the copy of a move that never switched, or that was gone back on, and forgets the
/// move.
async fn remove_copy(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    move_id: Uuid,
    why: &str,
) -> Result<(), Kept> {
    let Some(record) = record_of_move(&daemon.store, id, move_id).await? else {
        return Ok(());
    };
    if let Some(ended) = daemon.disk_moves.late_work(id) {
        return Err(Kept::InWork(ended));
    }
    if record.step.is_switched() {
        // The switch was made after all, although it was reported as failed.
        follow_database(daemon, id).await;
        keep_until_started(daemon, id, move_id).await;
        return Ok(());
    }
    let instance = read_instance(&daemon.store, id).await?;
    let (_, to) = places(daemon, &instance, &record);
    if let Some(location) = missing(&to).await {
        return Err(Kept::Away(location));
    }
    let trashed = {
        let lock = daemon.instance_update_lock(id);
        let _updating = lock.lock().await;
        if daemon.shutdown.is_cancelled() {
            return Err(Kept::Shutdown);
        }
        // Again, now that nothing else changes it.
        let Some(record) = record_of_move(&daemon.store, id, move_id).await? else {
            return Ok(());
        };
        let instance = read_instance(&daemon.store, id).await?;
        let trashed = take_unswitched(daemon, &instance, &record, why).await?;
        daemon
            .store
            .call(move |store| store.end_disk_move(id, move_id))
            .await?;
        trashed
    };
    let gates = Gates::of(daemon);
    let limit = gates.patience(REMOVING_LIMIT);
    let mut erasing = Box::pin(erase(gates, trashed));
    // The move is over, and nothing depends on when these are gone.
    if tokio::time::timeout(limit, &mut erasing).await.is_err() {
        daemon.disk_moves.spawn(erasing);
    }
    Ok(())
}

/// Moves the copy of a move that did not switch out of the way; the caller holds the account's
/// update lock. Answers what to erase.
async fn take_unswitched(
    daemon: &Arc<Daemon>,
    instance: &Instance,
    record: &DiskMoveRecord,
    why: &str,
) -> Result<Vec<PathBuf>, Kept> {
    if record.step.is_switched() {
        return Err(Kept::Failed(io::Error::other(
            "the copy is the account's disk",
        )));
    }
    // A switch that was reported as failed may be in the database's log all the same, and count
    // again after a restart. Once this is written, it cannot.
    let (id, move_id) = (instance.id, record.move_id);
    let (step, total, why) = (record.step, record.total_bytes, why.to_owned());
    daemon
        .store
        .call(move |store| store.save_disk_move(id, move_id, step, total, Some(&why)))
        .await?;
    if read_instance(&daemon.store, id).await?.disk_location != record.from {
        return Err(Kept::Failed(io::Error::other(
            "the account's disk is not where the move began",
        )));
    }
    let (from, to) = places(daemon, instance, record);
    let (data, moved) = (daemon.paths.data_dir().to_owned(), record.clone());
    let (there, record) = (to.clone(), record.clone());
    let take = move |permit: &Permit| {
        if from.is_created()? {
            from.holds_disk()
                .and_then(|()| keep_original(&from, move_id, permit))
                .map_err(|error| Kept::at(&from, error))?;
        }
        flush_database(&data)?;
        take_copy(&there, &moved, permit)
    };
    let place = to.clone();
    let is_left = move |folder: &Path| Ok(is_empty(folder)? || is_needless(folder, &to, &record)?);
    taking(daemon, &place, REMOVING_LIMIT, take, is_left).await
}

/// A power cut may have taken back a switch after which the original was marked. It is the
/// account's disk again, and says so no more. Blocks.
fn keep_original(from: &Place, move_id: Uuid, permit: &Permit) -> io::Result<()> {
    let home = from.home();
    if marker_in(&home)?.is_some_and(|marker| is_of(&marker, from.account(), move_id)) {
        permit.ask()?;
        marker::remove(&home)?;
    }
    Ok(())
}

/// Tries again whenever what kept the files is over.
fn remove_copy_later(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    move_id: Uuid,
    why: String,
    mut kept: Kept,
) {
    let owned = Arc::clone(daemon);
    daemon.disk_moves.spawn(async move {
        while is_over(&owned, &kept).await {
            match remove_copy(&owned, id, move_id, &why).await {
                Err(again) => kept = again,
                Ok(()) => return,
            }
            kept.log(id);
        }
    });
}

/// Waits until nothing keeps the files any more; `false` when that is not worth waiting for, or
/// once the daemon ends.
async fn is_over(daemon: &Arc<Daemon>, kept: &Kept) -> bool {
    match kept {
        Kept::Away(location) => is_back(daemon, *location).await,
        Kept::InWork(ended) => tokio::select! {
            () = ended.cancelled() => true,
            () = daemon.shutdown.cancelled() => false,
        },
        Kept::Failed(_) | Kept::NotOurs(_) | Kept::Shutdown => false,
    }
}

/// Waits for a place that is away; `false` once the daemon ends or the place is forgotten.
async fn is_back(daemon: &Arc<Daemon>, location: DiskLocationId) -> bool {
    let back = async {
        tokio::time::sleep(PAUSE).await;
        disk_locations::until_back(daemon, location).await
    };
    tokio::select! {
        is_back = back => is_back,
        () = daemon.shutdown.cancelled() => false,
    }
}

/// The original stays: clients see it, and it goes once the account started from the copy.
pub(super) async fn keep_until_started(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid) {
    show_original(daemon, id, move_id).await;
    remove_by_itself(daemon, id, move_id);
}

/// The original goes in the background, once the account started from the copy.
pub(super) fn remove_by_itself(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid) {
    let owned = Arc::clone(daemon);
    daemon
        .disk_moves
        .spawn(async move { remove_once_started(&owned, id, move_id).await });
}

/// Tells clients what the account's last move left, and whether going back to it is possible.
/// A move ends only after this, and the next ones wait for that, so a disk that stops answering
/// holds nobody up for long.
pub(super) async fn show_original(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid) {
    let Ok(Some(record)) = record_of_move(&daemon.store, id, move_id).await else {
        return;
    };
    // An account without a disk left nothing to go back to.
    let Some(copied) = record.total_bytes else {
        return;
    };
    let Ok(instance) = read_instance(&daemon.store, id).await else {
        return;
    };
    let from = Place::of(daemon, &instance, record.from);
    let folder = from.home();
    let (mut bytes, mut is_used) = (copied, None);
    let look = in_time(move || {
        let is_there = is_folder(&folder)?;
        Ok((is_there, is_there && !is_original(&folder, &record)?))
    });
    if answers(&from).await
        && let Ok((is_there, found)) = look.await
    {
        is_used = Some(found);
        // One that is being deleted may have another name already, and still takes its room.
        if is_there || daemon.disk_moves.late_work(id).is_none() {
            bytes = measure(daemon, from.home()).await.unwrap_or(copied);
        }
    }
    // Under the lock: whoever deletes it or goes back to it meanwhile says so afterwards.
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    if let Ok(Some(record)) = record_of_move(&daemon.store, id, move_id).await
        && record.step.is_switched()
        && let Some(handle) = daemon.instances.get(id)
    {
        // While its disk does not answer, what was seen last still holds.
        let is_used_elsewhere = is_used.unwrap_or_else(|| {
            handle.with_status(|status| {
                let old = status.old_disk.as_ref();
                old.is_some_and(|old| old.is_used_elsewhere)
            })
        });
        handle.set_old_disk(Some(OldDisk {
            path: from.shown(),
            bytes,
            can_go_back: record.step == DiskMoveStep::Confirming,
            is_used_elsewhere,
        }));
    }
}

/// What deleting the original in `folder` frees.
async fn measure(daemon: &Daemon, folder: PathBuf) -> io::Result<u64> {
    let gates = Gates::of(daemon);
    let limit = gates.patience(files::MEASURE_LIMIT + GRACE);
    within(limit, move || {
        gates.pass_blocking(MovePoint::Measuring)?;
        Ok(files::freed_by_deleting(&folder))
    })
    .await
}

/// Looks again at the originals that accounts can still go back to and whose place was there when
/// last seen: another computer may have used one since. The caller says when, as a disk is not
/// woken for this alone.
pub(crate) fn look_again(daemon: &Arc<Daemon>) {
    let owned = Arc::clone(daemon);
    daemon.disk_moves.spawn(async move {
        let look = async {
            let Ok(records) = owned.store.call(|store| store.disk_moves()).await else {
                return;
            };
            for record in records {
                let is_there = record.from.is_some_and(|location| {
                    let missing = owned.disk_locations.missing_place(location);
                    missing.is_none()
                });
                if is_there && can_go_back(&owned, record.instance) {
                    show_original(&owned, record.instance, record.move_id).await;
                }
            }
        };
        tokio::select! {
            () = look => {}
            () = owned.shutdown.cancelled() => {}
        }
    });
}

/// Whether clients see an original that the account can go back to.
fn can_go_back(daemon: &Daemon, id: InstanceId) -> bool {
    daemon.instances.get(id).is_some_and(|handle| {
        handle.with_status(|status| status.old_disk.as_ref().is_some_and(|old| old.can_go_back))
    })
}

/// Follows the account until its Linux came up from the copy, then deletes the original.
async fn remove_once_started(daemon: &Arc<Daemon>, id: InstanceId, move_id: Uuid) {
    let Some(mut status) = daemon.instances.get(id).map(|handle| handle.watch_status()) else {
        return;
    };
    loop {
        let state = status.borrow_and_update().state.clone();
        if matches!(
            state,
            InstanceState::Running | InstanceState::Stopped | InstanceState::Failed { .. }
        ) {
            match record_of_move(&daemon.store, id, move_id).await {
                Ok(Some(record)) if record.step == DiskMoveStep::RemovingOld => break,
                Ok(None) => return,
                _ => {}
            }
        }
        let is_over = tokio::select! {
            changed = status.wait_for(|status| status.state != state) => changed.is_err(),
            () = daemon.shutdown.cancelled() => true,
        };
        if is_over {
            return;
        }
    }
    show_original(daemon, id, move_id).await;
    while let Err(kept) = remove_original(daemon, id, move_id).await {
        if !matches!(kept, Kept::Away(_)) {
            kept.log(id);
        }
        // Its place may have been away when clients last heard of it.
        if matches!(kept, Kept::NotOurs(_)) {
            show_original(daemon, id, move_id).await;
        }
        if !is_over(daemon, &kept).await {
            return;
        }
    }
}

/// Deletes the original after Linux started from the copy, and forgets the move. Answers how
/// much room that made. While its disk does not answer, the move is not forgotten.
pub(super) async fn remove_original(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    move_id: Uuid,
) -> Result<u64, Kept> {
    let Some(record) = record_of_move(&daemon.store, id, move_id).await? else {
        return Ok(0);
    };
    if let Some(ended) = daemon.disk_moves.late_work(id) {
        return Err(Kept::InWork(ended));
    }
    let instance = read_instance(&daemon.store, id).await?;
    let (from, to) = places(daemon, &instance, &record);
    if let Some(location) = missing(&to).await {
        return Err(Kept::Away(location));
    }
    let away = missing(&from).await;
    let gates = Gates::of(daemon);
    let lock = daemon.instance_update_lock(id);
    let trashed = {
        let _updating = lock.lock().await;
        if daemon.shutdown.is_cancelled() {
            return Err(Kept::Shutdown);
        }
        // Again, now that nothing else changes it.
        let Some(record) = record_of_move(&daemon.store, id, move_id).await? else {
            return Ok(0);
        };
        let instance = read_instance(&daemon.store, id).await?;
        if record.step != DiskMoveStep::RemovingOld || instance.disk_location != record.to {
            return Err(Kept::Failed(io::Error::other(
                "Linux has not started from the copy",
            )));
        }
        take_switched(daemon, &instance, &record, away).await?
    };
    if gates.pass(MovePoint::Trashed).await.is_err() {
        return Err(Kept::Shutdown);
    }
    let freed = match trashed.first() {
        Some(folder) => erase_original(daemon, id, folder.clone()).await?,
        None => 0,
    };
    {
        let _updating = lock.lock().await;
        forget(daemon, id, move_id).await?;
    }
    tell_later(daemon);
    Ok(freed)
}

/// Moves what the switched move `record` left into the trash; the caller holds the account's
/// update lock. Answers what to erase.
async fn take_switched(
    daemon: &Arc<Daemon>,
    instance: &Instance,
    record: &DiskMoveRecord,
    away: Option<DiskLocationId>,
) -> Result<Vec<PathBuf>, Kept> {
    let (from, to) = places(daemon, instance, record);
    let (data, moved) = (daemon.paths.data_dir().to_owned(), record.clone());
    let (place, record) = (from.clone(), record.clone());
    let take = move |permit: &Permit| {
        let original = take_left(&data, &moved, &from, &to, away, permit)?;
        Ok(original.into_iter().collect())
    };
    let is_left = move |folder: &Path| is_original(folder, &record);
    taking(daemon, &place, REMOVING_LIMIT, take, is_left).await
}

/// Erases the original, which is in the trash as `folder`. Answers how much room that made.
async fn erase_original(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    folder: PathBuf,
) -> Result<u64, Kept> {
    let measured = folder.clone();
    let freed = within(files::MEASURE_LIMIT + GRACE, move || {
        Ok(files::freed_by_deleting(&measured))
    });
    let freed = freed.await.unwrap_or(0);
    let gates = Gates::of(daemon);
    let limit = gates.patience(REMOVING_LIMIT);
    let mut erasing = Box::pin(erase(gates, vec![folder.clone()]));
    if tokio::time::timeout(limit, &mut erasing).await.is_err() {
        return Err(Kept::InWork(outlast(daemon, id, erasing)));
    }
    if daemon.shutdown.is_cancelled() {
        return Err(Kept::Shutdown);
    }
    let is_left = in_time(move || is_taken(&folder)).await.unwrap_or(true);
    Ok(if is_left { 0 } else { freed })
}

/// The move is over, and nothing of it is left to show. Two that delete the original may both
/// come here.
pub(super) async fn forget(daemon: &Daemon, id: InstanceId, move_id: Uuid) -> Result<(), ApiError> {
    let ended = daemon
        .store
        .call(move |store| store.end_disk_move(id, move_id))
        .await;
    if let Err(error) = ended
        && !matches!(record_of_move(&daemon.store, id, move_id).await, Ok(None))
    {
        return Err(error);
    }
    if let Some(handle) = daemon.instances.get(id) {
        handle.set_old_disk(None);
    }
    Ok(())
}

/// Ends the account's earlier move before the next one begins; the caller holds the account's
/// update lock. What an unplugged disk keeps is written down, to go once that is back.
pub(super) async fn settle_earlier(
    daemon: &Arc<Daemon>,
    instance: &Instance,
) -> Result<(), ApiError> {
    // What the last move began may still change its folders, even once that is forgotten.
    if daemon.disk_moves.late_work(instance.id).is_some() {
        return Err(in_progress(instance.name.as_str()));
    }
    let Some(record) = record_of(&daemon.store, instance.id).await? else {
        return Ok(());
    };
    // Both copies may still be wanted.
    if record.step == DiskMoveStep::Confirming {
        return Err(in_progress(instance.name.as_str()));
    }
    let (from, to) = places(daemon, instance, &record);
    let (here, left) = if record.step.is_switched() {
        (to, from)
    } else {
        (from, to)
    };
    if here.id() != instance.disk_location {
        return Err(ApiError::internal(
            "the account's disk is not where its last move says",
        ));
    }
    if !answers(&here).await {
        let error = io::ErrorKind::NotFound.into();
        return Err(away(instance, &here, error));
    }
    let away_from = missing(&left).await;
    let why = record.error.as_deref().unwrap_or(INTERRUPTED);
    let taken = if record.step.is_switched() {
        take_switched(daemon, instance, &record, away_from).await
    } else if let Some(location) = away_from {
        Err(Kept::Away(location))
    } else {
        take_unswitched(daemon, instance, &record, why).await
    };
    let trashed = match taken {
        Ok(trashed) => trashed,
        Err(Kept::Away(location)) if Some(location) == left.id() => {
            Kept::Away(location).log(instance.id);
            // The copy may have had either name; each goes only with this move's marker.
            let folders = [left.staging_name(), left.home_name()];
            let leftovers = written_down(instance, &left, record.move_id, &folders);
            daemon
                .store
                .call(move |store| store.add_disk_leftovers(&leftovers))
                .await?;
            Vec::new()
        }
        // It stays for good, which must not keep the account from moving again.
        Err(kept @ Kept::NotOurs(_)) => {
            kept.log(instance.id);
            Vec::new()
        }
        Err(Kept::Failed(error)) => return Err(could_not_delete(&error)),
        // It goes by itself once its disk answers.
        Err(kept @ Kept::InWork(_)) => {
            kept.log(instance.id);
            if record.step.is_switched() {
                remove_by_itself(daemon, instance.id, record.move_id);
            } else {
                remove_copy_later(daemon, instance.id, record.move_id, why.to_owned(), kept);
            }
            return Err(in_progress(instance.name.as_str()));
        }
        Err(Kept::Away(_) | Kept::Shutdown) => {
            let error = io::ErrorKind::NotFound.into();
            return Err(away(instance, &here, error));
        }
    };
    forget(daemon, instance.id, record.move_id).await?;
    daemon.disk_moves.spawn(erase(Gates::of(daemon), trashed));
    Ok(())
}

pub(super) fn could_not_delete(error: &io::Error) -> ApiError {
    internal("could not delete the files a disk move left", error)
}

/// What a move left in a place on another disk, for `crate::account_files` to delete there; the
/// data folder needs no such record.
pub(super) fn written_down(
    instance: &Instance,
    place: &Place,
    move_id: Uuid,
    folders: &[String],
) -> Vec<DiskLeftoverRecord> {
    let Some(location) = place.id() else {
        return Vec::new();
    };
    folders
        .iter()
        .map(|folder| DiskLeftoverRecord {
            location,
            folder: folder.clone(),
            instance: instance.id,
            move_id: Some(move_id),
            path: place.shown(),
            account: instance.name.to_string(),
            deleted_at: Timestamp::now(),
        })
        .collect()
}

/// Takes stock of the moves an earlier daemon did not finish, before any client comes and any
/// account starts. The accounts can be used at once; what takes time goes on by itself.
pub(crate) async fn recover(daemon: &Arc<Daemon>) {
    let records = match daemon.store.call(|store| store.disk_moves()).await {
        Ok(records) => records,
        Err(error) => {
            tracing::error!(code = %error.code, "could not read the unfinished disk moves");
            return;
        }
    };
    for record in records {
        let Ok(instance) = read_instance(&daemon.store, record.instance).await else {
            continue;
        };
        tracing::info!(instance = %instance.id, step = record.step.as_str(), "an earlier daemon left a disk move");
        if record.step.is_switched() {
            resume(daemon, &instance, record);
        } else {
            if record.error.is_none() {
                let to = Place::of(daemon, &instance, record.to).shown();
                daemon.disk_moves.unfinished().push((instance.id, to));
                note_once_told(daemon, instance.id, record.move_id);
            }
            let why = record.error.as_deref().unwrap_or(INTERRUPTED);
            undo_later(daemon, instance.id, record.move_id, why);
        }
    }
    let owned = Arc::clone(daemon);
    daemon.disk_moves.spawn(async move { sweep(&owned).await });
}

/// The account is in the new place: the original goes once Linux has started from there.
fn resume(daemon: &Arc<Daemon>, instance: &Instance, record: DiskMoveRecord) {
    let (id, move_id) = (instance.id, record.move_id);
    let (from, to) = places(daemon, instance, &record);
    if let Some(bytes) = record.total_bytes
        && let Some(handle) = daemon.instances.get(id)
    {
        handle.set_old_disk(Some(OldDisk {
            path: from.shown(),
            bytes,
            can_go_back: record.step == DiskMoveStep::Confirming,
            // Told again once its disk has answered.
            is_used_elsewhere: false,
        }));
    }
    let owned = Arc::clone(daemon);
    daemon.disk_moves.spawn(async move {
        loop {
            match finish_switch(&owned, &record, &from, &to).await {
                Ok(Completed::Disk) => break,
                Ok(Completed::Nothing) => return,
                Err(kept) => {
                    kept.log(id);
                    if !matches!(kept, Kept::InWork(_)) || !is_over(&owned, &kept).await {
                        break;
                    }
                }
            }
        }
        show_original(&owned, id, move_id).await;
        remove_once_started(&owned, id, move_id).await;
    });
}

/// What a switch that was cut short has brought to the new place.
enum Completed {
    Disk,
    /// The account had no disk when it moved, or the move is over by now.
    Nothing,
}

/// Completes a switch the last daemon was cut off in.
async fn finish_switch(
    daemon: &Arc<Daemon>,
    record: &DiskMoveRecord,
    from: &Place,
    to: &Place,
) -> Result<Completed, Kept> {
    let (id, move_id) = (record.instance, record.move_id);
    let away = missing(to).await;
    let (original, moved) = (from.clone(), record.clone());
    let is_original_there = in_time(move || {
        original.check()?;
        is_original(&original.home(), &moved)
    });
    let is_original_there = is_original_there.await.unwrap_or(false);
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    // Again: the account may have gone back meanwhile.
    let record = record_of_move(&daemon.store, id, move_id).await?;
    let Some(record) = record.filter(|record| record.step.is_switched()) else {
        return Ok(Completed::Nothing);
    };
    if record.total_bytes.is_none() {
        end_empty(daemon, move_id, from.clone()).await?;
        return Ok(Completed::Nothing);
    }
    if let Some(location) = away {
        return Err(Kept::Away(location));
    }
    let new = to.clone();
    let complete = move |permit: &Permit| {
        complete_switch(&new, move_id, permit).map_err(|error| Kept::at(&new, error))
    };
    changing(daemon, id, ANSWER_LIMIT, complete, |()| async {}).await?;
    if is_original_there {
        mark(daemon, from, Marker::new(id, move_id, State::Left)).await;
    }
    Ok(Completed::Disk)
}

/// The copy has its final name and says that it is the account's disk, as before the database
/// changed. Blocks.
fn complete_switch(to: &Place, move_id: Uuid, permit: &Permit) -> io::Result<()> {
    to.check()?;
    let (home, staging) = (to.home(), to.staging());
    let is_ours = |folder: &Path| -> io::Result<bool> {
        Ok(marker_in(folder)?.is_some_and(|marker| is_of(&marker, to.account(), move_id)))
    };
    // The database outlived a power cut that the folder's new name did not.
    if !is_taken(&home)? && is_ours(&staging)? {
        permit.ask()?;
        rename_when_free(&staging, &home)?;
        files::flush_folder(to.parent())?;
    }
    if is_ours(&home)? {
        permit.ask()?;
        marker::write(&home, &Marker::new(to.account(), move_id, State::Current))?;
    }
    Ok(())
}

/// Deletes what earlier moves left in the data folder without a record of them.
async fn sweep(daemon: &Arc<Daemon>) {
    let Ok(instances) = daemon.store.call(|store| store.list_instances()).await else {
        return;
    };
    for instance in instances {
        if daemon.shutdown.is_cancelled() {
            return;
        }
        match sweep_account(daemon, instance.id).await {
            Ok(trashed) => erase(Gates::of(daemon), trashed).await,
            Err(kept) => kept.log(instance.id),
        }
    }
}

async fn sweep_account(daemon: &Arc<Daemon>, id: InstanceId) -> Result<Vec<PathBuf>, Kept> {
    let instance = read_instance(&daemon.store, id).await?;
    let data = Place::of(daemon, &instance, None);
    if blocking(move || is_tidy(&data)).await? {
        return Ok(Vec::new());
    }
    let here = Place::of(daemon, &instance, instance.disk_location);
    if let Some(location) = missing(&here).await {
        return Err(Kept::Away(location));
    }
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    // A move with a record looks after its own files.
    if record_of(&daemon.store, id).await?.is_some() {
        return Ok(Vec::new());
    }
    // Again, now that nothing else changes it.
    let instance = read_instance(&daemon.store, id).await?;
    let data = Place::of(daemon, &instance, None);
    let here = Place::of(daemon, &instance, instance.disk_location);
    let place = data.clone();
    let take = move |permit: &Permit| take_unrecorded(&data, &here, permit);
    // The data folder is this computer's alone.
    taking(daemon, &place, REMOVING_LIMIT, take, |_| Ok(true)).await
}

/// Whether nothing in the data folder says that a move made or left it. Blocks.
fn is_tidy(data: &Place) -> io::Result<bool> {
    Ok(marker_in(&data.home())?.is_none() && !is_taken(&data.staging())?)
}

/// `here` is where the database says the account's disk is. Blocks.
fn take_unrecorded(data: &Place, here: &Place, permit: &Permit) -> Result<Vec<PathBuf>, Kept> {
    if is_tidy(data)? {
        return Ok(Vec::new());
    }
    here.holds_disk().map_err(|error| Kept::at(here, error))?;
    if here.id().is_some() {
        return Ok(clear_data_folder(data, here, permit)?);
    }
    // The account's own disk needs no marker without a move.
    if marker_in(&data.home())?.is_some() {
        permit.ask()?;
        marker::remove(&data.home())?;
    }
    Ok(take_stale(data, &[data.staging()], permit)?)
}

#[cfg(test)]
#[path = "leftovers_tests.rs"]
mod tests;
