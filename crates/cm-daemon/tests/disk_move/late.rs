//! A disk that does not answer until long after its move gave up on it. What it does then is
//! neither kept nor in the way of the next move.

use std::io::ErrorKind;
use std::time::Duration;

use cm_daemon::testing::{MoveGate, MovePoint, give_up_soon, stop_moves_at};
use cm_proto::{ApiError, DiskMoveOutcome, ErrorCode, InstanceState, OldDisk};

use super::files::{marked, names};
use super::support::{
    DATA, FIRST, Place, SECOND, World, assert_failed, assert_moved, reached, until,
};

/// What the account's last move began still goes on.
#[track_caller]
fn assert_in_progress(answer: Result<(), ApiError>) {
    let refused = answer.unwrap_err();
    assert_eq!(refused.code, ErrorCode::DiskMoveInProgress, "{refused:?}");
}

/// The account goes on from `from`, but does not move while `hangs` still works in `to`.
async fn goes_on(mut world: World, to: Place, hangs: MoveGate) {
    let from = world.in_use();
    let before = world.stamps(from);
    for place in [to, SECOND] {
        assert_in_progress(world.ask(place).await);
    }
    hangs.go_on();
    world.settles().await;
    assert_eq!(world.in_use(), from);
    assert_eq!(world.stamps(from), before);
    world.starts().await;
    assert_moved(&world.moves(to).await);
    world.settles().await;
    world.starts().await;
}

#[tokio::test]
async fn a_copy_that_gets_its_name_too_late() {
    async fn is_not_used(from: Place, to: Place, point: MovePoint) {
        let mut world = World::new(from).await;
        let impatience = give_up_soon(world.paths.data_dir());
        let gate = world.stopped_at(to, point).await;
        assert_failed(&world.outcome().await, "copy");
        drop(impatience);
        assert_eq!(world.in_use(), from);
        goes_on(world, to, gate).await;
    }
    tokio::join!(
        is_not_used(DATA, FIRST, MovePoint::Naming),
        is_not_used(DATA, FIRST, MovePoint::Renamed),
        is_not_used(DATA, FIRST, MovePoint::Marking),
        is_not_used(FIRST, DATA, MovePoint::Naming),
        is_not_used(FIRST, DATA, MovePoint::Renamed),
        is_not_used(FIRST, DATA, MovePoint::Marking),
    );
}

/// The account is gone by the time the disk writes into the copy which move made it. Until that
/// is done, the disk does not count as there.
#[tokio::test]
async fn a_copy_that_is_marked_after_its_account_was_deleted() {
    let mut world = World::new(DATA).await;
    let impatience = give_up_soon(world.paths.data_dir());
    let gate = world.stopped_at(FIRST, MovePoint::Marking).await;
    assert_failed(&world.outcome().await, "copy");
    drop(impatience);
    let copy = world.folder(FIRST);
    world.disks[0].becomes_another();
    world.delete().await.unwrap();
    assert!(!world.store().disk_leftovers().unwrap().is_empty());
    assert_eq!(marked(&copy).as_deref(), Some("copying"));
    gate.go_on();
    until(|| marked(&copy).as_deref() == Some("current")).await;

    world.disks[0].becomes_itself_again();
    until(|| !copy.exists() && world.store().disk_leftovers().unwrap().is_empty()).await;
}

#[tokio::test]
async fn a_copy_that_hangs_as_the_move_is_called_off() {
    let mut world = World::new(DATA).await;
    let impatience = give_up_soon(world.paths.data_dir());
    let gate = world.stopped_at(FIRST, MovePoint::Copying).await;
    world.cancel().await;
    assert_eq!(world.outcome().await, DiskMoveOutcome::Cancelled);
    drop(impatience);
    goes_on(world, FIRST, gate).await;
}

/// The move is off either way.
#[tokio::test]
async fn a_copy_that_hangs_as_it_is_deleted() {
    async fn goes_later(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let copied = world.stopped_at(to, MovePoint::Copied).await;
        let impatience = give_up_soon(world.paths.data_dir());
        let hangs = stop_moves_at(world.paths.data_dir(), MovePoint::Discarding);
        world.cancel().await;
        copied.go_on();
        assert_eq!(world.outcome().await, DiskMoveOutcome::Cancelled);
        reached(&hangs).await;
        drop(impatience);
        goes_on(world, to, hangs).await;
    }
    tokio::join!(goes_later(DATA, FIRST), goes_later(FIRST, DATA));
}

/// Once it is in the trash, nothing waits for it: the account can even move there again.
#[tokio::test]
async fn a_copy_that_hangs_as_it_is_erased() {
    async fn keeps_nobody(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let copied = world.stopped_at(to, MovePoint::Copied).await;
        let discards = stop_moves_at(world.paths.data_dir(), MovePoint::Discarding);
        world.cancel().await;
        copied.go_on();
        reached(&discards).await;
        // How long that may take is settled by now.
        let impatience = give_up_soon(world.paths.data_dir());
        let hangs = stop_moves_at(world.paths.data_dir(), MovePoint::Erasing);
        discards.go_on();
        assert_eq!(world.outcome().await, DiskMoveOutcome::Cancelled);
        reached(&hangs).await;
        drop(impatience);
        assert_eq!(world.in_use(), from);
        world.starts().await;
        assert_moved(&world.moves(to).await);
        hangs.go_on();
        world.settles().await;
        world.starts().await;
    }
    tokio::join!(keeps_nobody(DATA, FIRST), keeps_nobody(FIRST, DATA));
}

/// The account's disk moved, and the one it had before hangs at `point` as it is deleted.
async fn hangs_as_it_is_deleted(from: Place, to: Place, point: MovePoint) -> (World, MoveGate) {
    let mut world = World::new(from).await;
    let switched = world.stopped_at(to, MovePoint::Switched).await;
    let _impatience = give_up_soon(world.paths.data_dir());
    let hangs = stop_moves_at(world.paths.data_dir(), point);
    switched.go_on();
    assert_eq!(world.outcome().await, DiskMoveOutcome::Moved { freed: 0 });
    reached(&hangs).await;
    assert_eq!(world.in_use(), to);
    (world, hangs)
}

/// The account can be used at once. Nobody touches the folders of its last move until the disk
/// answers, and then the original goes by itself.
#[tokio::test]
async fn an_original_that_hangs_as_it_is_deleted() {
    async fn keeps_nobody(from: Place, to: Place, point: MovePoint) {
        let (mut world, hangs) = hangs_as_it_is_deleted(from, to, point).await;
        let status = world.status().await;
        assert_eq!(status.state, InstanceState::Stopped);
        let old = status.old_disk.unwrap();
        assert!(!old.can_go_back && !old.is_used_elsewhere, "{old:?}");
        assert!(old.bytes > 0, "it still takes its room");
        let is_there = point == MovePoint::Discarding;
        assert_eq!(world.folder(from).exists(), is_there);
        let before = is_there.then(|| world.stamps(from));

        world.starts().await;
        for place in [from, SECOND] {
            assert_in_progress(world.ask(place).await);
        }
        assert_in_progress(world.remove_old().await);
        assert!(world.record().is_some());
        assert_eq!(is_there.then(|| world.stamps(from)), before);

        hangs.go_on();
        world.settles().await;
        world.becomes(|status| status.old_disk.is_none()).await;
        world.starts().await;
        assert_moved(&world.moves(from).await);
        world.settles().await;
        world.starts().await;
    }
    tokio::join!(
        keeps_nobody(DATA, FIRST, MovePoint::Discarding),
        keeps_nobody(DATA, FIRST, MovePoint::Discarded),
        keeps_nobody(DATA, FIRST, MovePoint::Erasing),
        keeps_nobody(FIRST, DATA, MovePoint::Discarding),
        keeps_nobody(FIRST, DATA, MovePoint::Discarded),
        keeps_nobody(FIRST, DATA, MovePoint::Erasing),
    );
}

/// Nobody else would look for what the disk still moves into its trash then.
#[tokio::test]
async fn an_original_that_hangs_until_its_account_is_deleted() {
    async fn goes_too(point: MovePoint) {
        let (world, hangs) = hangs_as_it_is_deleted(FIRST, DATA, point).await;
        world.delete().await.unwrap();
        hangs.go_on();
        until(|| {
            !world.folder(FIRST).exists()
                && names(&world.trash(FIRST)).is_empty()
                && world.store().disk_leftovers().unwrap().is_empty()
        })
        .await;
    }
    tokio::join!(
        goes_too(MovePoint::Discarding),
        goes_too(MovePoint::Discarded),
        goes_too(MovePoint::Erasing),
    );
}

/// The next move first deletes what the last one could not.
#[tokio::test]
async fn an_original_that_hangs_as_the_next_move_begins() {
    async fn keeps_nobody(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let switched = world.stopped_at(to, MovePoint::Switched).await;
        // At the end of the move, and when it is tried again.
        let fails = [(); 2].map(|()| {
            let data = world.paths.data_dir();
            stop_moves_at(data, MovePoint::Discarding)
        });
        switched.go_on();
        for gate in fails {
            reached(&gate).await;
            gate.fail(ErrorKind::PermissionDenied);
        }
        assert_eq!(world.outcome().await, DiskMoveOutcome::Moved { freed: 0 });
        let before = world.stamps(from);

        let impatience = give_up_soon(world.paths.data_dir());
        let hangs = stop_moves_at(world.paths.data_dir(), MovePoint::Discarding);
        assert_in_progress(world.ask(SECOND).await);
        reached(&hangs).await;
        drop(impatience);
        assert_eq!(world.in_use(), to);
        world.starts().await;
        assert_in_progress(world.ask(SECOND).await);
        assert_eq!(world.stamps(from), before);

        hangs.go_on();
        world.settles().await;
        assert_moved(&world.moves(SECOND).await);
        world.settles().await;
        world.starts().await;
    }
    tokio::join!(keeps_nobody(DATA, FIRST), keeps_nobody(FIRST, DATA));
}

/// Somebody does not want to wait until the account has started from the copy.
#[tokio::test]
async fn an_original_that_hangs_as_it_is_to_go_at_once() {
    async fn goes_later(from: Place, to: Place) {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        let impatience = give_up_soon(world.paths.data_dir());
        let hangs = stop_moves_at(world.paths.data_dir(), MovePoint::Discarding);
        assert_in_progress(world.remove_old().await);
        reached(&hangs).await;
        drop(impatience);
        let is_given_up = |old: &OldDisk| !old.can_go_back;
        world
            .becomes(|status| status.old_disk.as_ref().is_some_and(is_given_up))
            .await;
        world.starts().await;
        assert_in_progress(world.remove_old().await);

        hangs.go_on();
        world.settles().await;
        world.becomes(|status| status.old_disk.is_none()).await;
        assert_moved(&world.moves(from).await);
        world.settles().await;
        world.starts().await;
    }
    tokio::join!(goes_later(DATA, FIRST), goes_later(FIRST, DATA));
}

/// The account stays where it is, and what it had before goes on saying which move left it: only
/// by that anybody can tell later that it may go.
#[tokio::test]
async fn an_original_that_hangs_as_the_account_goes_back() {
    async fn says_what_it_is(from: Place, to: Place) -> World {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        let before = world.stamps(from);
        let impatience = give_up_soon(world.paths.data_dir());
        let hangs = stop_moves_at(world.paths.data_dir(), MovePoint::BackMarking);
        let refused = world.back().await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::DiskMissing, "{refused:?}");
        reached(&hangs).await;
        drop(impatience);
        assert_eq!(world.in_use(), to);
        assert_in_progress(world.back().await);
        assert_in_progress(world.remove_old().await);
        assert_in_progress(world.ask(SECOND).await);

        hangs.go_on();
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(marked(&world.folder(from)).as_deref(), Some("left"));
        assert_eq!(world.stamps(from), before);
        assert!(world.status().await.old_disk.unwrap().can_go_back);
        world
    }
    async fn goes_back(from: Place, to: Place) {
        let world = says_what_it_is(from, to).await;
        world.back().await.unwrap();
        assert_eq!(world.in_use(), from);
        world.settles().await;
        world.starts().await;
    }
    async fn starts(from: Place, to: Place) {
        let world = says_what_it_is(from, to).await;
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
    }
    async fn is_deleted() {
        let world = says_what_it_is(FIRST, DATA).await;
        let folder = world.folder(FIRST);
        world.disks[0].disconnect();
        world.delete().await.unwrap();
        world.disks[0].connect();
        until(|| !folder.exists() && world.store().disk_leftovers().unwrap().is_empty()).await;
    }
    tokio::join!(
        goes_back(DATA, FIRST),
        goes_back(FIRST, DATA),
        starts(FIRST, DATA),
        is_deleted(),
    );
}

/// How much the original takes is only there to be shown: the move ends without it, and others
/// get their turn.
#[tokio::test]
async fn an_original_that_hangs_while_it_is_measured() {
    async fn keeps_nobody(from: Place, to: Place) {
        let mut world = World::new(from).await;
        world.proxy_works(false);
        let switched = world.stopped_at(to, MovePoint::Switched).await;
        let impatience = give_up_soon(world.paths.data_dir());
        let hangs = stop_moves_at(world.paths.data_dir(), MovePoint::Measuring);
        switched.go_on();
        let outcome = world.outcome().await;
        assert!(
            matches!(outcome, DiskMoveOutcome::NotChecked { .. }),
            "{outcome:?}"
        );
        reached(&hangs).await;
        drop(impatience);
        world.proxy_works(true);

        let status = world.status().await;
        assert_eq!(status.state, InstanceState::Stopped);
        let old = status.old_disk.unwrap();
        assert!(old.can_go_back && !old.is_used_elsewhere, "{old:?}");
        assert_eq!(Some(old.bytes), world.record().unwrap().total_bytes);
        let other = world.other;
        world.ask_for(other, to).await.unwrap();
        assert_moved(&world.outcome_of(other).await);

        hangs.go_on();
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
    }
    tokio::join!(keeps_nobody(DATA, FIRST), keeps_nobody(FIRST, DATA));
}

/// The next daemon knows of nothing that hangs, and what was made is undone by its record.
#[tokio::test]
async fn a_daemon_that_ends_meanwhile() {
    for point in [MovePoint::Naming, MovePoint::Renamed, MovePoint::Marking] {
        let mut world = World::new(DATA).await;
        let impatience = give_up_soon(world.paths.data_dir());
        let _gate = world.stopped_at(FIRST, point).await;
        assert_failed(&world.outcome().await, "copy");
        drop(impatience);
        assert!(world.record().is_some());
        let mut world = world.restarted().await;
        world.settles().await;
        assert_eq!(world.in_use(), DATA);
        assert_moved(&world.moves(FIRST).await);
        world.settles().await;
        world.starts().await;
    }
    for (from, to) in [(DATA, FIRST), (FIRST, DATA)] {
        for point in [
            MovePoint::Discarding,
            MovePoint::Discarded,
            MovePoint::Erasing,
        ] {
            let (world, _hangs) = hangs_as_it_is_deleted(from, to, point).await;
            let world = world.restarted().await;
            world.settles().await;
            assert_eq!(world.in_use(), to);
            world.starts().await;
        }
    }
}
