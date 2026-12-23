//! Moves whose disks are unplugged, or replaced by others, at any moment. What cannot be
//! deleted then goes once the disk is back, and nothing is made where a disk was.

use std::fs;

use cm_daemon::testing::MovePoint;
use cm_proto::{DiskMoveOutcome, ErrorCode, Event, NoticeCode};

use super::support::{DATA, FIRST, SECOND, World, assert_failed, assert_moved, until};
use crate::common::disks::start_account;

#[tokio::test]
async fn the_new_place_goes_away_before_the_switch() {
    async fn goes_away(points: &[MovePoint]) {
        let mut world = World::new(DATA).await;
        let before = world.stamps(DATA);
        for point in points {
            let gate = world.stopped_at(FIRST, *point).await;
            world.disks[0].disconnect();
            gate.go_on();
            let outcome = world.outcome().await;
            assert!(
                matches!(outcome, DiskMoveOutcome::Failed { .. }),
                "{outcome:?}"
            );
            assert!(!world.disks[0].is_connected());
            assert_eq!(world.in_use(), DATA, "{point:?}");
            assert_eq!(world.stamps(DATA), before);
            // Nobody waits for the disk.
            world.starts().await;

            world.disks[0].connect();
            world.settles().await;
            assert_eq!(world.in_use(), DATA);
        }
        assert_moved(&world.moves(FIRST).await);
        world.settles().await;
    }
    tokio::join!(
        goes_away(&[MovePoint::Holding, MovePoint::Checking, MovePoint::Copying]),
        goes_away(&[MovePoint::Copied, MovePoint::Verified, MovePoint::Renamed]),
    );
}

#[tokio::test]
async fn the_new_place_is_gone_while_copying() {
    let mut world = World::new(DATA).await;
    let gate = world.stopped_at(FIRST, MovePoint::Copied).await;
    world.disks[0].disconnect();
    // A Mac may leave the empty folder that the disk was mounted at.
    fs::create_dir(&world.disks[0].mounted).unwrap();
    gate.go_on();
    assert_failed(&world.outcome().await, "target_lost");
    world.starts().await;
    let mut world = world.restarted().await;
    world.starts().await;
    world.ask(FIRST).await.unwrap_err();
    // Nothing is made there: the disk would hide it, or not come back under its name.
    fs::remove_dir(&world.disks[0].mounted).unwrap();

    world.disks[0].connect();
    world.settles().await;
    assert_moved(&world.moves(FIRST).await);
    world.settles().await;
}

/// The account's disk is on what was unplugged, and the original waits.
#[tokio::test]
async fn the_new_place_goes_away_after_the_switch() {
    async fn unplugged(point: MovePoint) -> World {
        let mut world = World::new(DATA).await;
        let before = world.stamps(DATA);
        let gate = world.stopped_at(FIRST, point).await;
        world.disks[0].disconnect();
        gate.go_on();
        let outcome = world.outcome().await;
        let DiskMoveOutcome::StartFailed { error } = &outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(error.code, ErrorCode::DiskMissing, "{error:?}");
        assert_eq!(world.in_use(), FIRST);
        assert_eq!(world.stamps(DATA), before);
        // No start makes the account another disk.
        let refused = start_account(&world.client, "Work").await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::DiskMissing, "{refused:?}");
        assert!(!world.disks[0].is_connected());
        assert_eq!(world.stamps(DATA), before);
        world
    }
    async fn comes_back(point: MovePoint) {
        let world = unplugged(point).await;
        let world = world.restarted().await;
        world.becomes(|status| status.disk_missing.is_some()).await;
        world.disks[0].connect();
        world.sees_its_disk().await;
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), FIRST);
    }
    async fn goes_on_without_it(point: MovePoint) {
        let world = unplugged(point).await;
        let before = world.stamps(DATA);
        world.back().await.unwrap();
        assert_eq!(world.in_use(), DATA);
        world.starts().await;
        let world = world.restarted().await;
        world.starts().await;
        assert_eq!(world.stamps(DATA), before);
        world.disks[0].connect();
        world.settles().await;
        assert_eq!(world.in_use(), DATA);
        assert_eq!(world.stamps(DATA), before);
    }
    tokio::join!(
        comes_back(MovePoint::Marked),
        comes_back(MovePoint::Switched),
        goes_on_without_it(MovePoint::Marked),
        goes_on_without_it(MovePoint::Switched),
    );
}

/// The original may only go while the copy is seen.
#[tokio::test]
async fn the_new_place_goes_away_before_the_original_goes() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let gate = world.stopped_at(FIRST, MovePoint::Confirmed).await;
    world.disks[0].disconnect();
    gate.go_on();
    assert_eq!(world.outcome().await, DiskMoveOutcome::Moved { freed: 0 });
    world.remove_old().await.unwrap_err();
    assert_eq!(world.stamps(DATA), before);
    let world = world.restarted().await;
    world.remove_old().await.unwrap_err();
    assert_eq!(world.in_use(), FIRST);
    assert_eq!(world.stamps(DATA), before);

    world.disks[0].connect();
    world.settles().await;
    world.starts().await;
}

#[tokio::test]
async fn the_old_place_goes_away() {
    async fn before_the_switch() {
        let mut world = World::new(FIRST).await;
        for point in [MovePoint::Checking, MovePoint::Copying, MovePoint::Verified] {
            let gate = world.stopped_at(DATA, point).await;
            world.disks[0].disconnect();
            gate.go_on();
            assert_failed(&world.outcome().await, "copy");
            assert_eq!(world.in_use(), FIRST, "{point:?}");
            start_account(&world.client, "Work").await.unwrap_err();
            world.disks[0].connect();
            world.settles().await;
            world.starts().await;
        }
    }
    async fn after_the_start() {
        let mut world = World::new(FIRST).await;
        let gate = world.stopped_at(SECOND, MovePoint::Confirmed).await;
        world.disks[0].disconnect();
        gate.go_on();
        assert_eq!(world.outcome().await, DiskMoveOutcome::Moved { freed: 0 });
        assert_eq!(world.in_use(), SECOND);
        world.starts().await;
        // The account can move on; what it left goes once that disk is back.
        assert_moved(&world.moves(DATA).await);
        world.starts().await;
        world.disks[0].connect();
        world.settles().await;
        assert_eq!(world.in_use(), DATA);
    }
    /// Nothing in it says that the account has another disk now. It goes because nothing has
    /// changed it since.
    async fn around_the_switch(point: MovePoint, restarts: bool) {
        let mut world = World::new(FIRST).await;
        let gate = world.stopped_at(DATA, point).await;
        world.disks[0].disconnect();
        gate.go_on();
        assert_eq!(world.outcome().await, DiskMoveOutcome::Moved { freed: 0 });
        world.starts().await;
        world.disks[0].connect();
        let world = if restarts {
            world.restarted().await
        } else {
            world
        };
        world.settles().await;
        world.starts().await;
        assert_eq!(world.in_use(), DATA);
    }
    tokio::join!(
        before_the_switch(),
        after_the_start(),
        around_the_switch(MovePoint::Renamed, false),
        around_the_switch(MovePoint::Renamed, true),
        around_the_switch(MovePoint::Switched, false),
        around_the_switch(MovePoint::Switched, true),
    );
}

/// Another disk has the name of the one the copy goes to.
#[tokio::test]
async fn another_disk_is_in_the_new_place() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    for point in [MovePoint::Copied, MovePoint::Verified, MovePoint::Renamed] {
        let gate = world.stopped_at(FIRST, point).await;
        world.disks[0].becomes_another();
        gate.go_on();
        assert_failed(&world.outcome().await, "target_lost");
        assert_eq!(world.in_use(), DATA, "{point:?}");
        assert_eq!(world.stamps(DATA), before);
        world.starts().await;
        // Nothing is deleted from a disk that is not the one.
        assert!(world.staging(FIRST).exists() || world.folder(FIRST).exists());
        world.disks[0].becomes_itself_again();
        world.settles().await;
    }
    world.moves_unchecked(FIRST).await;
    world.disks[0].becomes_another();
    let refused = start_account(&world.client, "Work").await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::DiskMissing, "{refused:?}");
    world.remove_old().await.unwrap_err();
    assert_eq!(world.stamps(DATA), before);
    world.disks[0].becomes_itself_again();
    world.sees_its_disk().await;
    world.starts().await;
    world.settles().await;
    assert_eq!(world.in_use(), FIRST);
}

/// The daemon ends while the disk is away, and an account in use waits for nothing.
#[tokio::test]
async fn a_move_cut_short_whose_place_is_away() {
    let world = World::new(DATA).await;
    let _gate = world.stopped_at(FIRST, MovePoint::Verified).await;
    world.disks[0].disconnect();
    let mut world = world.restarted().await;
    world.starts().await;
    // What is left there is written down, so the account can already go elsewhere.
    assert_moved(&world.moves(SECOND).await);
    assert_moved(&world.moves(DATA).await);
    world.starts().await;
    world.disks[0].connect();
    world.settles().await;
}

fn is_unfinished(event: &Event) -> bool {
    matches!(event, Event::Notice(notice) if notice.code == NoticeCode::DiskMoveUnfinished)
}

/// Whether clients hear that a move was not finished. They do before anything that happens later,
/// such as that another account has its disk in another place.
async fn hears_of_a_move(world: &mut World) -> bool {
    let other = world.other;
    world.ask_for(other, SECOND).await.unwrap();
    world
        .event(|event| match event {
            Event::DiskMoveEnded(ended) if ended.instance == other => Some(false),
            event => is_unfinished(&event).then_some(true),
        })
        .await
}

/// The copy waits for its disk, but how the move ended was told already.
#[tokio::test]
async fn a_move_whose_end_was_told() {
    async fn is_not_told_again(is_cancelled: bool) {
        let mut world = World::new(DATA).await;
        let gate = world.stopped_at(FIRST, MovePoint::Copied).await;
        world.disks[0].disconnect();
        if is_cancelled {
            world.cancel().await;
        }
        gate.go_on();
        let outcome = world.outcome().await;
        assert_eq!(outcome == DiskMoveOutcome::Cancelled, is_cancelled);
        let mut world = world.restarted().await;
        assert!(!hears_of_a_move(&mut world).await);
        world.disks[0].connect();
        world.settles().await;
        world.starts().await;
    }
    tokio::join!(is_not_told_again(false), is_not_told_again(true));
}

/// Only the daemon after the one that was cut off tells of it, however long the copy stays.
#[tokio::test]
async fn a_move_cut_short_is_told_once() {
    let world = World::new(DATA).await;
    let _gate = world.stopped_at(FIRST, MovePoint::Copied).await;
    world.disks[0].disconnect();
    let mut world = world.restarted().await;
    world
        .event(|event| is_unfinished(&event).then_some(()))
        .await;
    until(|| world.record().unwrap().error.is_some()).await;
    let mut world = world.restarted().await;
    assert!(!hears_of_a_move(&mut world).await);
    world.disks[0].connect();
    world.settles().await;
    world.starts().await;
}

/// The disk stops answering in the middle of a write.
#[tokio::test]
async fn a_disk_that_hangs_does_not_keep_the_account() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let gate = world.stopped_at(FIRST, MovePoint::Copying).await;
    world.cancel().await;
    assert_eq!(world.outcome().await, DiskMoveOutcome::Cancelled);
    world.starts().await;
    // The write comes back after all.
    gate.go_on();
    world.settles().await;
    assert_eq!(world.stamps(DATA), before);
    assert_moved(&world.moves(FIRST).await);
    world.settles().await;
}
