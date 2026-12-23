//! A disk that does not answer until long after its move gave up on it. What it does then is
//! neither kept nor in the way of the next move.

use cm_daemon::testing::{MoveGate, MovePoint, give_up_soon};
use cm_proto::{DiskMoveOutcome, ErrorCode};

use super::support::{DATA, FIRST, Place, SECOND, World, assert_failed, assert_moved};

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
        is_not_used(FIRST, DATA, MovePoint::Naming),
        is_not_used(FIRST, DATA, MovePoint::Renamed),
    );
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

/// The next daemon knows of nothing that hangs, and what was made is undone by its record.
#[tokio::test]
async fn a_daemon_that_ends_meanwhile() {
    for point in [MovePoint::Naming, MovePoint::Renamed] {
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
