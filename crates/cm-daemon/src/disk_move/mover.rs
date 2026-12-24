//! One move, from waiting its turn to deleting the original.

use std::io;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::KeptStopped;
use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_proto::{ApiError, DiskMoveEnded, DiskMoveOutcome, DiskMoveStage, ErrorCode, Event};
use cm_store::{DiskMoveRecord, DiskMoveStep};
use cm_vm::disk::{Contents, DiskHold};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::files::{self, Original};
use super::gate::{self, Gates, MovePoint};
use super::late::{Permit, outlast};
use super::leftovers::{self, Kept};
use super::marker::{self, Marker, State};
use super::place::{Place, create_private, is_taken, marker_in};
use super::progress::{ALL_STAGES, CLONE_STAGES, EMPTY_STAGES, Progress};
use super::{
    answers, away, blocking, follow_switch, in_progress, keep_stopped, read_instance,
    record_of_move, stop_first, tell_later,
};
use crate::daemon::Daemon;
use crate::disk_locations;
use crate::folder_move::rename_when_free;
use crate::instance::{InstanceHandle, Moving};

/// How often a start that only tries the disk is asked for while something else keeps accounts
/// from starting.
const TRIES: usize = 5;
/// How long file work gets to end once the move is called off. A disk that does not answer must
/// not keep the account.
const STUCK_LIMIT: Duration = Duration::from_secs(10);
/// How long naming the finished copy may take. A person cannot call that off, and other accounts
/// wait for it.
const NAMING_LIMIT: Duration = Duration::from_secs(120);

pub(super) struct Move {
    daemon: Arc<Daemon>,
    handle: InstanceHandle,
    /// As it was when the move began.
    instance: Instance,
    move_id: Uuid,
    from: Place,
    to: Place,
    cancel: CancellationToken,
    progress: Arc<Progress>,
    gates: Gates,
}

/// Why a move does not go on.
enum Stop {
    Cancelled,
    Failed(ApiError),
    /// The daemon ends. The next one finds everything as it is, and undoes or finishes it.
    Shutdown,
}

/// What came to the new place.
enum Moved {
    Disk,
    /// The account never started: only where its disk will be made changed.
    Nothing,
}

impl Move {
    /// Marks the account as moving and records the move. When it fails nothing has changed.
    pub(super) async fn plan(
        daemon: &Arc<Daemon>,
        id: InstanceId,
        to: Option<DiskLocationId>,
    ) -> Result<Self, ApiError> {
        let instance = read_instance(&daemon.store, id).await?;
        let handle = daemon
            .instances
            .get(id)
            .ok_or_else(|| ApiError::not_found("account", id))?;
        handle
            .begin_move(Moving {
                to: Place::of(daemon, &instance, to).shown(),
                stage: DiskMoveStage::Waiting,
                stages: ALL_STAGES.to_vec(),
            })
            .await?;
        let planned = Self::record(daemon, &handle, id, to).await;
        if planned.is_err() {
            handle.finish_move(None).await;
        }
        planned
    }

    async fn record(
        daemon: &Arc<Daemon>,
        handle: &InstanceHandle,
        id: InstanceId,
        to: Option<DiskLocationId>,
    ) -> Result<Self, ApiError> {
        let lock = daemon.instance_update_lock(id);
        let _updating = lock.lock().await;
        // Again, now that nothing else moves it.
        let instance = read_instance(&daemon.store, id).await?;
        let from = instance.disk_location;
        if from == to {
            return Err(ApiError::invalid_request(
                "the account's Linux disk is there already",
            ));
        }
        leftovers::settle_earlier(daemon, &instance).await?;
        let move_id = Uuid::new_v4();
        let record = DiskMoveRecord {
            instance: id,
            move_id,
            from,
            to,
            step: DiskMoveStep::Holding,
            started_at: Timestamp::now(),
            total_bytes: None,
            error: None,
        };
        daemon
            .store
            .call(move |store| store.begin_disk_move(&record))
            .await?;
        let cancel = CancellationToken::new();
        daemon.disk_moves.cancels().insert(id, cancel.clone());
        let from = Place::of(daemon, &instance, from);
        let to = Place::of(daemon, &instance, to);
        let progress = Progress::new(daemon.events.clone(), handle.clone(), id, to.shown());
        Ok(Self {
            daemon: Arc::clone(daemon),
            handle: handle.clone(),
            instance,
            move_id,
            from,
            to,
            cancel,
            progress: Arc::new(progress),
            gates: Gates::of(daemon),
        })
    }

    pub(super) async fn run(self) {
        let Some(outcome) = self.take_turn().await else {
            return;
        };
        let id = self.instance.id;
        tracing::info!(instance = %id, ?outcome, "the move of an account's disk ended");
        self.daemon.disk_moves.cancels().remove(&id);
        let error = match &outcome {
            DiskMoveOutcome::StartFailed { error } => Some(error.clone()),
            _ => None,
        };
        self.handle.finish_move(error).await;
        self.daemon
            .events
            .publish(Event::DiskMoveEnded(Box::new(DiskMoveEnded {
                instance: id,
                from: self.from.shown(),
                to: self.to.shown(),
                outcome,
            })));
        tell_later(&self.daemon);
    }

    /// `None` when the daemon ends first.
    async fn take_turn(&self) -> Option<DiskMoveOutcome> {
        let turn = self
            .unless_stopped(self.daemon.disk_moves.turn.lock())
            .await;
        // The first Linux to start is the one that tries the new disk.
        let mut kept = None;
        let brought = match &turn {
            Ok(_turn) => self.bring_over(&mut kept).await,
            Err(Stop::Shutdown) => Err(Stop::Shutdown),
            Err(_) => Err(Stop::Cancelled),
        };
        match brought {
            Ok(Moved::Disk) => {
                drop(kept);
                self.confirm().await
            }
            Ok(Moved::Nothing) => Some(DiskMoveOutcome::Moved { freed: 0 }),
            Err(Stop::Shutdown) => None,
            Err(Stop::Cancelled) => {
                self.undo("cancelled").await;
                Some(DiskMoveOutcome::Cancelled)
            }
            Err(Stop::Failed(error)) => {
                tracing::warn!(instance = %self.instance.id, code = %error.code, message = %error.message, "could not move an account's disk");
                self.undo(error.param("reason").unwrap_or(error.code.as_str()))
                    .await;
                Some(DiskMoveOutcome::Failed { error })
            }
        }
    }

    /// The account keeps the disk it has; what the move made goes.
    async fn undo(&self, why: &str) {
        let (daemon, id) = (&self.daemon, self.instance.id);
        leftovers::undo(daemon, id, self.move_id, why).await;
        leftovers::note_end(daemon, id, self.move_id, why).await;
    }

    /// `kept` keeps Linux stopped until the caller is done.
    async fn bring_over(&self, kept: &mut Option<KeptStopped>) -> Result<Moved, Stop> {
        self.pass(MovePoint::Waiting).await?;
        self.progress.stage(DiskMoveStage::Preparing, 0);
        *kept = self
            .unless_stopped(keep_stopped(&self.handle))
            .await?
            .map_err(Stop::Failed)?;
        let from = self.from.clone();
        if !self.work(move || has_disk(&from)).await? {
            self.progress.plan(EMPTY_STAGES);
            self.move_nothing(kept.as_ref()).await?;
            return Ok(Moved::Nothing);
        }
        let hold = self.hold().await?;
        self.pass(MovePoint::Holding).await?;

        self.save(DiskMoveStep::Checking, None).await?;
        let (home, there) = (self.from.home(), self.to.parent().to_owned());
        let data = self.daemon.paths.data_dir().to_owned();
        let (originals, is_clone) = self
            .work(move || {
                let originals = files::survey(&home)?;
                let is_clone = gate::clones_for_free(&data, &home, &there);
                Ok((Arc::new(originals), is_clone))
            })
            .await?;
        let bytes = files::total_allocated(&originals);
        self.save(DiskMoveStep::Checking, Some(bytes)).await?;
        self.check_room(if is_clone { 0 } else { bytes }).await?;
        self.clear_way().await?;
        self.pass(MovePoint::Checking).await?;

        self.save(DiskMoveStep::Copying, Some(bytes)).await?;
        if !(is_clone && self.clone_files(&originals).await?) {
            self.copy_files(&originals, bytes).await?;
        }
        self.switch(originals, bytes, kept.as_ref()).await?;
        // Until here nothing could write to the original.
        drop(hold);
        Ok(Moved::Disk)
    }

    /// Keeps every Linux from the original while the move works on it.
    async fn hold(&self) -> Result<DiskHold, Stop> {
        let from = self.from.clone();
        let held = self
            .attempt(move || {
                from.holds_disk()?;
                // Which parts of a file hold data is only certain once they are on the disk, and
                // Windows flushes no file that is held.
                files::flush_files(&from.home())?;
                cm_vm::disk::hold_disk(&from.home())
            })
            .await?;
        match held {
            Ok(Some(hold)) => Ok(hold),
            Ok(None) => Err(Stop::Failed(stop_first())),
            Err(error) => Err(Stop::Failed(away(&self.instance, &self.from, error))),
        }
    }

    async fn check_room(&self, bytes: u64) -> Result<(), Stop> {
        let to = self.to.id();
        self.unless_stopped(disk_locations::check_room(&self.daemon, to, bytes))
            .await?
            .map_err(Stop::Failed)
    }

    /// The move ends when anything is where the copy goes: another computer may use the place
    /// too. Only the data folder is this computer's alone, and what an earlier move left there
    /// is deleted.
    async fn clear_way(&self) -> Result<(), Stop> {
        let (from, to) = (self.from.clone(), self.to.clone());
        let trashed = self
            .work(move || {
                to.check()?;
                let trashed = leftovers::clear_data_folder(&to, &from, &Permit::default())?;
                for folder in [to.staging(), to.home()] {
                    if is_taken(&folder)? {
                        return Err(io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            format!("{} is in the way", folder.display()),
                        ));
                    }
                }
                Ok(trashed)
            })
            .await?;
        self.daemon
            .disk_moves
            .spawn(leftovers::erase(self.gates.clone(), trashed));
        Ok(())
    }

    /// `false` when the file system does not clone after all; nothing is left then.
    async fn clone_files(&self, originals: &Arc<Vec<Original>>) -> Result<bool, Stop> {
        self.progress.plan(CLONE_STAGES);
        self.progress.stage(DiskMoveStage::Copying, 0);
        let (from, to, marker) = (
            self.from.home(),
            self.to.clone(),
            self.marker(State::Copying),
        );
        let originals = Arc::clone(originals);
        let is_cloned = self
            .work(move || {
                let staging = make_staging(&to, &marker)?;
                let is_cloned = files::clone_all(&from, &staging, &originals)?;
                if !is_cloned {
                    std::fs::remove_dir_all(&staging)?;
                }
                Ok(is_cloned)
            })
            .await?;
        if is_cloned {
            self.pass(MovePoint::Copied).await?;
        }
        Ok(is_cloned)
    }

    async fn copy_files(&self, originals: &Arc<Vec<Original>>, bytes: u64) -> Result<(), Stop> {
        self.check_room(bytes).await?;
        self.progress.plan(ALL_STAGES);
        self.progress.stage(DiskMoveStage::Copying, bytes);
        let written = self.write_copy(Arc::clone(originals)).await?;
        self.pass(MovePoint::Copied).await?;

        self.save(DiskMoveStep::Verifying, Some(bytes)).await?;
        self.progress.stage(DiskMoveStage::Verifying, bytes);
        let (staging, originals) = (self.to.staging(), Arc::clone(originals));
        let mut step = self.step();
        let is_same = self
            .work(move || files::are_as_written(&staging, &originals, &written, &mut step))
            .await?;
        if !is_same {
            return Err(Stop::Failed(self.error("mismatch", None)));
        }
        self.pass(MovePoint::Verified).await
    }

    async fn write_copy(&self, originals: Arc<Vec<Original>>) -> Result<Vec<Contents>, Stop> {
        let (from, to, marker) = (
            self.from.home(),
            self.to.clone(),
            self.marker(State::Copying),
        );
        let (mut step, gates) = (self.step(), self.gates.clone());
        self.work(move || {
            let staging = make_staging(&to, &marker)?;
            let mut stopped = None;
            let written = files::copy_all(&from, &staging, &originals, &mut |bytes| {
                if let Err(error) = gates.pass_blocking(MovePoint::Copying) {
                    stopped = Some(error);
                    return ControlFlow::Break(());
                }
                step(bytes)
            });
            match stopped {
                Some(error) => Err(error),
                None => written,
            }
        })
        .await
    }

    /// The copy becomes the account's disk. From here on nothing calls the move off.
    async fn switch(
        &self,
        originals: Arc<Vec<Original>>,
        bytes: u64,
        kept: Option<&KeptStopped>,
    ) -> Result<(), Stop> {
        self.save(DiskMoveStep::Switching, Some(bytes)).await?;
        self.progress.stage(DiskMoveStage::Switching, 0);
        let lock = self.daemon.instance_update_lock(self.instance.id);
        let _updating = lock.lock().await;
        let (from, to, marker) = (
            self.from.clone(),
            self.to.clone(),
            self.marker(State::Current),
        );
        let (gates, given_up) = (self.gates.clone(), CancellationToken::new());
        let is_given_up = given_up.clone();
        let mut naming = Box::pin(blocking(move || {
            name_copy(&from, &to, &originals, &marker, &gates, &is_given_up)
        }));
        let limit = self.gates.patience(NAMING_LIMIT);
        let named = match tokio::time::timeout(limit, &mut naming).await {
            Ok(named) => named,
            // What the disk does when it answers after all is undone with the move: the database
            // never hears of that copy.
            Err(_) => {
                given_up.cancel();
                self.give_up_on(naming);
                Err(io::ErrorKind::TimedOut.into())
            }
        };
        if let Err(error) = named {
            return Err(self.stopped_by(error).await);
        }
        self.pass(MovePoint::Marked).await?;
        self.name_new_disk().await?;
        follow_switch(&self.daemon, &self.to, kept).await;
        leftovers::flush_switch(&self.daemon, self.instance.id).await;
        leftovers::mark(&self.daemon, &self.from, self.marker(State::Left)).await;
        Ok(())
    }

    async fn name_new_disk(&self) -> Result<(), Stop> {
        let (id, move_id) = (self.instance.id, self.move_id);
        let store = &self.daemon.store;
        let switched = store
            .call(move |store| store.switch_disk(id, move_id))
            .await;
        let error = match (switched, self.pass(MovePoint::Switched).await) {
            (Ok(()), Ok(())) => return Ok(()),
            (_, Err(Stop::Failed(error))) | (Err(error), Ok(())) => error,
            (_, Err(stop)) => return Err(stop),
        };
        // An error may come after the change was made: only the database knows.
        match record_of_move(store, id, move_id).await {
            Ok(Some(record)) if record.step.is_switched() => Ok(()),
            _ => Err(Stop::Failed(error)),
        }
    }

    /// Only the place changes for an account without files.
    async fn move_nothing(&self, kept: Option<&KeptStopped>) -> Result<(), Stop> {
        self.save(DiskMoveStep::Checking, None).await?;
        self.check_room(0).await?;
        self.clear_way().await?;
        self.save(DiskMoveStep::Switching, None).await?;
        self.progress.stage(DiskMoveStage::Switching, 0);
        let (id, move_id) = (self.instance.id, self.move_id);
        let lock = self.daemon.instance_update_lock(id);
        let _updating = lock.lock().await;
        self.name_new_disk().await?;
        follow_switch(&self.daemon, &self.to, kept).await;
        let ended = leftovers::end_empty(&self.daemon, move_id, self.from.clone());
        if let Err(error) = ended.await {
            tracing::warn!(instance = %id, code = %error.code, "could not forget a finished disk move");
        }
        Ok(())
    }

    /// Starts Linux once from the new disk; only then does the original go.
    async fn confirm(&self) -> Option<DiskMoveOutcome> {
        self.progress.stage(DiskMoveStage::Confirming, 0);
        let (daemon, id, move_id) = (&self.daemon, self.instance.id, self.move_id);
        let tried = self.start_once().await;
        if daemon.shutdown.is_cancelled() {
            return None;
        }
        if let Err(error) = tried {
            // A start can still fail after Linux came up.
            let is_started = matches!(
                record_of_move(&daemon.store, id, move_id).await,
                Ok(Some(record)) if record.step == DiskMoveStep::RemovingOld
            );
            if !is_started {
                leftovers::keep_until_started(daemon, id, move_id).await;
                return Some(if concerns_disk(&error) {
                    DiskMoveOutcome::StartFailed { error }
                } else {
                    DiskMoveOutcome::NotChecked { error }
                });
            }
        }
        if self.gates.pass(MovePoint::Confirmed).await.is_err() {
            return None;
        }
        self.progress.stage(DiskMoveStage::RemovingOld, 0);
        match leftovers::remove_original(daemon, id, move_id).await {
            Ok(freed) => Some(DiskMoveOutcome::Moved { freed }),
            Err(Kept::Shutdown) => None,
            Err(kept) => {
                kept.log(id);
                leftovers::keep_until_started(daemon, id, move_id).await;
                Some(DiskMoveOutcome::Moved { freed: 0 })
            }
        }
    }

    async fn start_once(&self) -> Result<(), ApiError> {
        let mut last = Err(in_progress(self.instance.name.as_str()));
        for _ in 0..TRIES {
            tokio::select! {
                () = self.daemon.instances.until_unpaused() => {}
                () = self.daemon.shutdown.cancelled() => return last,
            }
            last = self.handle.try_disk().await;
            match &last {
                Err(error) if error.code == ErrorCode::Busy => {}
                _ => break,
            }
        }
        last
    }

    async fn save(&self, step: DiskMoveStep, total_bytes: Option<u64>) -> Result<(), Stop> {
        self.go_on()?;
        let (id, move_id) = (self.instance.id, self.move_id);
        self.daemon
            .store
            .call(move |store| store.save_disk_move(id, move_id, step, total_bytes, None))
            .await
            .map_err(Stop::Failed)
    }

    fn marker(&self, state: State) -> Marker {
        Marker::new(self.instance.id, self.move_id, state)
    }

    /// Fails once the person called the move off or the daemon ends.
    fn go_on(&self) -> Result<(), Stop> {
        if self.daemon.shutdown.is_cancelled() {
            Err(Stop::Shutdown)
        } else if self.cancel.is_cancelled() {
            Err(Stop::Cancelled)
        } else {
            Ok(())
        }
    }

    async fn unless_stopped<T>(&self, work: impl Future<Output = T>) -> Result<T, Stop> {
        tokio::select! {
            biased;
            () = self.daemon.shutdown.cancelled() => Err(Stop::Shutdown),
            () = self.cancel.cancelled() => Err(Stop::Cancelled),
            output = work => Ok(output),
        }
    }

    /// For the file work of [`Self::work`]: counts what it did, and ends it when the move stops.
    fn step(&self) -> impl FnMut(u64) -> ControlFlow<()> + Send + use<> {
        let progress = Arc::clone(&self.progress);
        let (cancel, shutdown) = (self.cancel.clone(), self.daemon.shutdown.clone());
        move |bytes| {
            progress.advance(bytes);
            if cancel.is_cancelled() || shutdown.is_cancelled() {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    }

    async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Result<T, Stop> {
        match self.attempt(work).await? {
            Ok(done) => Ok(done),
            Err(error) => Err(self.stopped_by(error).await),
        }
    }

    /// Runs file work before the switch. Once the move is called off nothing depends on what
    /// that still does: it only reads the original, and writes to a folder with this move's id,
    /// which stays until it is done.
    async fn attempt<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> io::Result<T> + Send + 'static,
    ) -> Result<io::Result<T>, Stop> {
        let mut work = Box::pin(blocking(work));
        let done = tokio::select! {
            biased;
            done = &mut work => done,
            () = self.called_off() => {
                let limit = self.gates.patience(STUCK_LIMIT);
                match tokio::time::timeout(limit, &mut work).await {
                    Ok(done) => done,
                    Err(_) => {
                        self.give_up_on(work);
                        Err(io::ErrorKind::TimedOut.into())
                    }
                }
            }
        };
        self.go_on()?;
        Ok(done)
    }

    fn give_up_on<T: 'static>(&self, work: impl Future<Output = io::Result<T>> + Send + 'static) {
        outlast(&self.daemon, self.instance.id, async move {
            drop(work.await);
        });
    }

    async fn called_off(&self) {
        tokio::select! {
            () = self.daemon.shutdown.cancelled() => {}
            () = self.cancel.cancelled() => {}
        }
    }

    async fn stopped_by(&self, error: io::Error) -> Stop {
        if self.daemon.shutdown.is_cancelled() {
            return Stop::Shutdown;
        }
        tracing::warn!(instance = %self.instance.id, %error, "moving an account's disk stopped");
        let reason = match error.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "target_full",
            _ if !answers(&self.to).await => "target_lost",
            io::ErrorKind::InvalidData => "mismatch",
            _ => return Stop::Failed(self.error("copy", Some(error.to_string()))),
        };
        Stop::Failed(self.error(reason, None))
    }

    fn error(&self, reason: &str, detail: Option<String>) -> ApiError {
        let error = ApiError::new(
            ErrorCode::DiskMoveFailed,
            format!("the account's Linux disk could not move ({reason})"),
        )
        .with_param("account", self.instance.name.as_str())
        .with_param("path", self.to.shown())
        .with_param("reason", reason);
        match detail {
            Some(detail) => error.with_param("detail", detail),
            None => error,
        }
    }

    async fn pass(&self, point: MovePoint) -> Result<(), Stop> {
        match self.gates.pass(point).await {
            Ok(()) => Ok(()),
            Err(error) => Err(self.stopped_by(error).await),
        }
    }
}

/// Whether the account has a disk to copy; one that never started has none. Without the account's
/// record nobody can tell what a disk in the data folder is, so the move ends. In a place on
/// another disk it is another computer's. Blocks.
fn has_disk(from: &Place) -> io::Result<bool> {
    if from.is_created()? {
        return Ok(true);
    }
    let home = from.home();
    if from.id().is_none() && !from.is_half_made()? && is_taken(&home)? {
        return Err(io::Error::other(format!(
            "{} is there without the account's record",
            home.display()
        )));
    }
    Ok(false)
}

/// The folder a copy is made in. Its marker comes before any content, so that what a power cut
/// leaves is known for a copy. Blocks.
fn make_staging(to: &Place, marker: &Marker) -> io::Result<PathBuf> {
    to.check()?;
    let staging = to.staging();
    create_private(&staging)?;
    marker::write(&staging, marker)?;
    files::flush_folder(to.parent())?;
    Ok(staging)
}

/// Gives the finished copy its final name and says in it what it is about to be. All of it is on
/// the disk before the database hears of it, and the original has not changed since it was
/// copied. Once it was given up on it writes nothing more. Blocks.
fn name_copy(
    from: &Place,
    to: &Place,
    originals: &[Original],
    marker: &Marker,
    gates: &Gates,
    given_up: &CancellationToken,
) -> io::Result<()> {
    let go_on = || match given_up.is_cancelled() {
        true => Err(io::Error::from(io::ErrorKind::TimedOut)),
        false => Ok(()),
    };
    if !files::is_unchanged(&from.home(), originals)? {
        return Err(files::changed());
    }
    to.check()?;
    let home = to.home();
    if is_taken(&home)? {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is in the way", home.display()),
        ));
    }
    gates.pass_blocking(MovePoint::Naming)?;
    go_on()?;
    rename_when_free(&to.staging(), &home)?;
    files::flush_folder(to.parent())?;
    gates.pass_blocking(MovePoint::Renamed)?;
    go_on()?;
    gates.pass_blocking(MovePoint::Marking)?;
    // On Windows writing it is also what makes the new name last.
    marker::write(&home, marker)?;
    // Another disk may have taken the place's name meanwhile.
    to.holds_disk()?;
    if marker_in(&home)? != Some(*marker) || !files::is_complete(&home, originals)? {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not the copy that was made", home.display()),
        ));
    }
    Ok(())
}

/// Whether a start can have failed because of the disk it started from. Anything else, such as
/// a proxy that does not answer, says nothing about the move.
fn concerns_disk(error: &ApiError) -> bool {
    matches!(
        error.code,
        ErrorCode::VmStartFailed
            | ErrorCode::VmCrashed
            | ErrorCode::GuestUnreachable
            | ErrorCode::DiskMissing
            | ErrorCode::NotEnoughDisk
            | ErrorCode::Internal
    )
}

#[cfg(test)]
mod tests {
    use cm_instance::InstanceDir;
    use cm_model::Profile;
    use cm_platform::Paths;

    use super::*;

    #[test]
    fn a_disk_without_the_accounts_record_is_no_account_without_a_disk() {
        let folder = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, folder.path().join("data"));
        let account = InstanceId::generate();
        let own = InstanceDir::new(&paths.instances_dir(), account.as_uuid());
        let from = Place::new(account, own.clone(), &paths);
        assert!(!has_disk(&from).unwrap());
        cm_platform::create_private_dir(&own.vm()).unwrap();
        assert!(has_disk(&from).is_err());
        // Making it broke off, so nobody used it.
        let creating = own.root().join(".creating");
        std::fs::write(&creating, "").unwrap();
        assert!(!has_disk(&from).unwrap());
        std::fs::remove_file(creating).unwrap();
        std::fs::write(own.record(), "{}").unwrap();
        assert!(has_disk(&from).unwrap());
    }

    #[test]
    fn only_what_the_disk_can_cause_counts_against_a_move() {
        for (code, is_disk) in [
            (ErrorCode::VmStartFailed, true),
            (ErrorCode::GuestUnreachable, true),
            (ErrorCode::DiskMissing, true),
            (ErrorCode::ProxyUnreachable, false),
            (ErrorCode::ProxyLocationUnknown, false),
            (ErrorCode::TimezoneNotSet, false),
            (ErrorCode::AuthRequired, false),
            (ErrorCode::VirtualizationUnavailable, false),
            (ErrorCode::Busy, false),
        ] {
            assert_eq!(concerns_disk(&ApiError::new(code, "")), is_disk, "{code}");
        }
    }
}
