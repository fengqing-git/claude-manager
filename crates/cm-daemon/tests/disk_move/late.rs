//! A disk that does not answer until long after its move gave up on it. What it does then is
//! neither kept nor in the way of the next move.

use cm_daemon::testing::{MoveGate, MovePoint, give_up_soon, stop_moves_at};
use cm_proto::{DiskMoveOutcome, ErrorCode, InstanceState};

use super::files::marked;
use super::support::{
    DATA, FIRST, Place, SECOND, World, assert_failed, assert_moved, reached, until,
};

/// The account goes on from `from`, but does not move while `hangs` still works in `to`.
async fn goes_on(mut world: World, to: Place, hangs: MoveGate) {
    let from = world.in_use();
    let before = world.stamps(from);
    for place in [to, SECOND] {
        let refused = world.ask(place).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::DiskMoveInProgress, "{refused:?}");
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
}
