//! Going back to the original while Linux has not started from the copy, and deleting the
//! original on request, or leaving it to the computer that used it since.

use std::io;
use std::path::Path;
use std::sync::Arc;

use cm_model::{Instance, InstanceId};
use cm_proto::{ApiError, DiskMoveStage, ErrorCode, InstanceState};
use cm_store::{DiskMoveRecord, DiskMoveStep};
use uuid::Uuid;

use super::gate::{Gates, MovePoint};
use super::late::{Permit, changing};
use super::leftovers::{self, Kept};
use super::marker::{self, Marker, State};
use super::place::{Place, is_folder, marker_in};
use super::{
    ANSWER_LIMIT, answers, away, follow_switch, in_progress, in_time, is_original, keep_stopped,
    read_instance, record_of, stop_first, tell_later,
};
use crate::daemon::Daemon;
use crate::errors::{Chain, internal};
use crate::instance::{InstanceHandle, Moving};

/// Why a record is there although the account has its original again: the copy has to go.
pub(super) const WENT_BACK: &str = "went_back";
/// The `reason` for not deleting an original that is another computer's by now.
const USED_ELSEWHERE: &str = "used_elsewhere";

/// Answers once the account has its original again; deleting the copy goes on by itself.
pub(super) async fn go_back(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    handle: &InstanceHandle,
) -> Result<(), ApiError> {
    let instance = read_instance(&daemon.store, id).await?;
    let record = open_record(daemon, id).await?;
    handle
        .begin_move(Moving {
            to: Place::of(daemon, &instance, record.from).shown(),
            stage: DiskMoveStage::Switching,
            stages: vec![DiskMoveStage::Switching],
        })
        .await?;
    let went = switch_back(daemon, id, handle).await;
    handle.finish_move(None).await;
    tell_later(daemon);
    let move_id = went?;
    tracing::info!(instance = %id, "an account went back to the disk it had before its move");
    leftovers::undo_later(daemon, id, move_id, WENT_BACK);
    Ok(())
}

/// The move whose original still counts.
async fn open_record(daemon: &Daemon, id: InstanceId) -> Result<DiskMoveRecord, ApiError> {
    record_of(&daemon.store, id)
        .await?
        .filter(|record| record.step == DiskMoveStep::Confirming && record.total_bytes.is_some())
        .ok_or_else(|| {
            ApiError::invalid_request("the account's Linux disk has nothing to go back to")
        })
}

async fn switch_back(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    handle: &InstanceHandle,
) -> Result<Uuid, ApiError> {
    let gates = Gates::of(daemon);
    // Linux starts from neither disk until it is settled which one is the account's.
    let kept = keep_stopped(handle).await?;
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    // Again: deleting the original may have begun.
    let record = open_record(daemon, id).await?;
    let instance = read_instance(&daemon.store, id).await?;
    if daemon.disk_moves.late_work(id).is_some() {
        return Err(in_progress(instance.name.as_str()));
    }
    let move_id = record.move_id;
    let from = Place::of(daemon, &instance, record.from);
    let to = Place::of(daemon, &instance, record.to);
    let is_copy_there = answers(&to).await;
    let (original, moved) = (from.clone(), record.clone());
    let before = in_time(move || {
        let home = original.home();
        if is_original(&home, &moved)? {
            return Ok(Some(Marker::new(id, move_id, State::Left)));
        }
        // Marked now, one that was used since would pass for what the move left.
        Ok(marker_in(&home)?.filter(Marker::is_in_use))
    })
    .await
    .unwrap_or_default();
    let (old, new) = (from.clone(), is_copy_there.then(|| to.clone()));
    let prepared = changing(
        daemon,
        id,
        gates.patience(ANSWER_LIMIT),
        move |permit| Ok(prepare(&old, new.as_ref(), permit)?),
        |_| async {},
    );
    let is_free = prepared.await.map_err(|kept| match kept {
        Kept::Failed(error) => away(&instance, &from, error),
        Kept::Shutdown => closing(),
        _ => away(&instance, &from, io::ErrorKind::TimedOut.into()),
    })?;
    if !is_free {
        return Err(stop_first());
    }
    gates
        .pass(MovePoint::BackMarked)
        .await
        .map_err(|_| closing())?;
    let places = (&from, &to);
    name_original(daemon, &gates, &instance, &record, places, before).await?;
    handle.set_old_disk(None);
    follow_switch(daemon, &from, kept.as_ref()).await;
    leftovers::flush_switch(daemon, id).await;
    Ok(move_id)
}

/// The original becomes the account's disk again, and the database knows that the copy is to go.
/// `before` is what the original has to say again if that fails.
async fn name_original(
    daemon: &Arc<Daemon>,
    gates: &Gates,
    instance: &Instance,
    record: &DiskMoveRecord,
    (from, to): (&Place, &Place),
    before: Option<Marker>,
) -> Result<(), ApiError> {
    let (id, move_id) = (instance.id, record.move_id);
    // Until the copy has a record of its own again.
    let written = leftovers::written_down(instance, to, move_id, &[to.home_name()]);
    let left = written.clone();
    let switched = daemon
        .store
        .call(move |store| {
            store.add_disk_leftovers(&left)?;
            store.switch_disk_back(id, move_id)
        })
        .await;
    let switched = match gates.pass(MovePoint::WentBack).await {
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(closing()),
        Err(error) => Err(internal("could not go back to an account's disk", &error)),
        Ok(()) => switched,
    };
    if let Err(error) = switched {
        // It may come after the change was made: only the database knows.
        if read_instance(&daemon.store, id).await?.disk_location != record.from {
            let unused = daemon
                .store
                .call(move |store| store.remove_disk_leftovers(&written));
            if let Err(error) = unused.await {
                tracing::warn!(instance = %id, code = %error.code, "could not forget a copy that stays");
            }
            if let Some(marker) = before {
                leftovers::mark(daemon, from, marker).await;
            }
            return Err(error);
        }
    }
    let copy = DiskMoveRecord {
        step: DiskMoveStep::Copying,
        error: Some(WENT_BACK.to_owned()),
        ..record.clone()
    };
    let recorded = daemon.store.call(move |store| {
        store.begin_disk_move(&copy)?;
        store.remove_disk_leftovers(&written)
    });
    if let Err(error) = recorded.await {
        tracing::warn!(instance = %id, code = %error.code, "could not record the copy an account went back from");
    }
    // The account has its disk either way.
    let _ = gates.pass(MovePoint::BackRecorded).await;
    Ok(())
}

/// Blocks. Makes sure that the original is whole and that nothing runs from the copy, if its
/// place is there. The disk in use never says that it is a left one; one that the account does
/// not go back to after all goes on saying so. `false` when Linux still runs.
fn prepare(from: &Place, to: Option<&Place>, permit: &Permit) -> io::Result<bool> {
    from.holds_disk()?;
    if let Some(to) = to
        && is_folder(&to.home()).unwrap_or(false)
    {
        match cm_vm::disk::hold_disk(&to.home()) {
            Ok(Some(_hold)) => {}
            Ok(None) => return Ok(false),
            // A copy that lacks files is a reason to go back.
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "the copy of an account's disk cannot be opened");
            }
        }
    }
    permit.ask_at(MovePoint::BackMarking)?;
    marker::remove(&from.home())?;
    Ok(true)
}

fn closing() -> ApiError {
    ApiError::new(ErrorCode::Cancelled, "Claude Manager is closing")
}

/// Answers once the original is gone. The copy has to be there: it is the account's only disk
/// from then on.
pub(super) async fn remove_now(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    handle: &InstanceHandle,
) -> Result<(), ApiError> {
    let removed = remove(daemon, id, handle).await;
    if let Err(error) = &removed
        && error.param("reason") == Some(USED_ELSEWHERE)
        && let Ok(record) = switched_record(daemon, id).await
    {
        // That may have happened since clients last heard of it.
        leftovers::show_original(daemon, id, record.move_id).await;
    }
    removed
}

async fn remove(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    handle: &InstanceHandle,
) -> Result<(), ApiError> {
    let instance = read_instance(&daemon.store, id).await?;
    if matches!(handle.status().state, InstanceState::Moving { .. }) {
        return Err(in_progress(instance.name.as_str()));
    }
    let record = switched_record(daemon, id).await?;
    let move_id = record.move_id;
    let from = Place::of(daemon, &instance, record.from);
    let to = Place::of(daemon, &instance, record.to);
    for place in [&to, &from] {
        if !answers(place).await {
            return Err(away(&instance, place, io::ErrorKind::NotFound.into()));
        }
    }
    {
        let lock = daemon.instance_update_lock(id);
        let _updating = lock.lock().await;
        // Again: the account may have gone back meanwhile.
        let record = switched_record(daemon, id).await?;
        if record.move_id != move_id || daemon.disk_moves.late_work(id).is_some() {
            return Err(in_progress(instance.name.as_str()));
        }
        let copy = to.clone();
        in_time(move || copy.holds_disk())
            .await
            .map_err(|error| away(&instance, &to, error))?;
        if record.step == DiskMoveStep::Confirming {
            // Refused before anything is saved, the account can still go back to it.
            let (original, moved) = (from.home(), record.clone());
            let is_used = in_time(move || {
                let has_disk = moved.total_bytes.is_some() && is_folder(&original)?;
                Ok(has_disk && !is_original(&original, &moved)?)
            });
            if is_used
                .await
                .map_err(|error| leftovers::could_not_delete(&error))?
            {
                return Err(used_since(&from.home()));
            }
            let (step, total) = (DiskMoveStep::RemovingOld, record.total_bytes);
            daemon
                .store
                .call(move |store| store.save_disk_move(id, move_id, step, total, None))
                .await?;
        }
    }
    match leftovers::remove_original(daemon, id, move_id).await {
        Ok(_) => Ok(()),
        Err(Kept::Away(_)) => Err(away(&instance, &from, io::ErrorKind::NotFound.into())),
        Err(Kept::Failed(error)) => Err(leftovers::could_not_delete(&error)),
        Err(Kept::NotOurs(folder)) => Err(used_since(&folder)),
        Err(kept @ Kept::InWork(_)) => {
            kept.log(id);
            leftovers::remove_by_itself(daemon, id, move_id);
            Err(in_progress(instance.name.as_str()))
        }
        Err(Kept::Shutdown) => Err(closing()),
    }
}

/// Answers once the move is forgotten whose original another computer used since. Nobody deletes
/// that one here, then or later.
pub(super) async fn keep_theirs(
    daemon: &Arc<Daemon>,
    id: InstanceId,
    handle: &InstanceHandle,
) -> Result<(), ApiError> {
    let instance = read_instance(&daemon.store, id).await?;
    if matches!(handle.status().state, InstanceState::Moving { .. }) {
        return Err(in_progress(instance.name.as_str()));
    }
    let lock = daemon.instance_update_lock(id);
    let _updating = lock.lock().await;
    let record = switched_record(daemon, id).await?;
    let is_theirs = handle.with_status(|status| {
        let old = status.old_disk.as_ref();
        old.is_some_and(|old| old.is_used_elsewhere)
    });
    // One the account can go back to is not decided on yet, and one that nobody used goes by
    // itself.
    if record.step != DiskMoveStep::RemovingOld || !is_theirs {
        return Err(ApiError::invalid_request(
            "what the last move left is not another computer's for good",
        ));
    }
    // Only its record says what a move's marker means. Without that, one in the data folder could
    // have these files tidied away.
    let mut marked = vec![Place::of(daemon, &instance, record.to)];
    if record.from.is_none() {
        marked.push(Place::of(daemon, &instance, None));
    }
    let unmark = move |permit: &Permit| {
        for place in marked {
            if place.check().is_ok() && is_folder(&place.home())? {
                permit.ask()?;
                marker::remove(&place.home())?;
            }
        }
        Ok(())
    };
    let unmarked = changing(daemon, id, ANSWER_LIMIT, unmark, |()| async {});
    unmarked.await.map_err(|kept| match kept {
        Kept::Failed(error) => internal("could not leave an account's old disk alone", &error),
        Kept::Shutdown => closing(),
        _ => in_progress(instance.name.as_str()),
    })?;
    leftovers::forget(daemon, id, record.move_id).await?;
    tracing::info!(instance = %id, "the disk an account had before its move stays with the computer that used it since");
    tell_later(daemon);
    Ok(())
}

fn used_since(folder: &Path) -> ApiError {
    leftovers::could_not_delete(&io::Error::other(format!(
        "{} is not as the move left it",
        folder.display()
    )))
    .with_param("reason", USED_ELSEWHERE)
}

async fn switched_record(daemon: &Daemon, id: InstanceId) -> Result<DiskMoveRecord, ApiError> {
    record_of(&daemon.store, id)
        .await?
        .filter(|record| record.step.is_switched())
        .ok_or_else(|| {
            ApiError::invalid_request("the last move of the account's Linux disk left nothing")
        })
}
