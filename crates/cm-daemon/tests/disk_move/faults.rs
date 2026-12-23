//! Moves in which something goes wrong: a file, a wait for the disk, or a change of the
//! database. The account always has a whole disk, and the one it had goes only when nothing can
//! take the other away again.

use std::io::ErrorKind;
use std::path::PathBuf;

use cm_daemon::testing::{MovePoint, fail_flushes_of, stop_moves_at};
use cm_proto::{DiskMoveOutcome, InstanceState};

use super::support::{DATA, FIRST, Place, Places, World, assert_failed, assert_moved, reached};
use crate::common::disks::start_account;

const BEFORE_THE_SWITCH: [MovePoint; 9] = [
    MovePoint::Waiting,
    MovePoint::Holding,
    MovePoint::Checking,
    MovePoint::Copying,
    MovePoint::Copied,
    MovePoint::Verified,
    MovePoint::Naming,
    MovePoint::Renamed,
    MovePoint::Marked,
];

/// Every step before the switch fails with `kind`, one move after the other.
async fn fails_everywhere(from: Place, to: Place, kind: ErrorKind, reason: &str) {
    let mut world = World::new(from).await;
    let before = world.stamps(from);
    for point in BEFORE_THE_SWITCH {
        world.stopped_at(to, point).await.fail(kind);
        assert_failed(&world.outcome().await, reason);
        assert_eq!(world.status().await.state, InstanceState::Stopped);
        world.settles().await;
        assert_eq!(world.in_use(), from, "{point:?}");
        assert_eq!(world.stamps(from), before, "{point:?}");
    }
    world.starts().await;
    assert_moved(&world.moves(to).await);
    world.settles().await;
    assert_eq!(world.in_use(), to);
}

#[tokio::test]
async fn a_disk_that_gets_full() {
    tokio::join!(
        fails_everywhere(DATA, FIRST, ErrorKind::StorageFull, "target_full"),
        fails_everywhere(FIRST, DATA, ErrorKind::QuotaExceeded, "target_full"),
    );
}

#[tokio::test]
async fn a_file_that_cannot_be_written() {
    tokio::join!(
        fails_everywhere(DATA, FIRST, ErrorKind::PermissionDenied, "copy"),
        fails_everywhere(FIRST, DATA, ErrorKind::PermissionDenied, "copy"),
    );
}

/// From `point` on, nothing in one folder reaches the disk any more.
async fn is_not_used(
    from: Place,
    to: Place,
    point: MovePoint,
    folder: fn(&Places, Place) -> PathBuf,
) {
    let mut world = World::new(from).await;
    let before = world.stamps(from);
    let gate = world.stopped_at(to, point).await;
    let fault = fail_flushes_of(&folder(&world, to));
    gate.go_on();
    let outcome = world.outcome().await;
    let error = assert_failed(&outcome, "copy");
    assert!(error.param("detail").is_some(), "{error:?}");
    assert_eq!(world.in_use(), from);
    assert_eq!(world.stamps(from), before);
    world.starts().await;

    // What could not go then goes now.
    drop(fault);
    let world = world.restarted().await;
    world.settles().await;
    assert_eq!(world.in_use(), from);
    assert_eq!(world.stamps(from), before);
}

#[tokio::test]
async fn a_copy_whose_content_does_not_reach_the_disk() {
    tokio::join!(
        is_not_used(DATA, FIRST, MovePoint::Copying, Places::staging),
        is_not_used(FIRST, DATA, MovePoint::Copying, Places::staging),
    );
}

#[tokio::test]
async fn a_copy_whose_name_does_not_reach_the_disk() {
    tokio::join!(
        is_not_used(DATA, FIRST, MovePoint::Verified, Places::root),
        is_not_used(FIRST, DATA, MovePoint::Verified, Places::root),
    );
}

#[tokio::test]
async fn a_copy_whose_marker_does_not_reach_the_disk() {
    tokio::join!(
        is_not_used(DATA, FIRST, MovePoint::Renamed, Places::folder),
        is_not_used(FIRST, DATA, MovePoint::Renamed, Places::folder),
    );
}

#[tokio::test]
async fn changes_that_were_made_but_reported_as_failed() {
    async fn both(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let gate = world.stopped_at(to, MovePoint::Switched).await;
        gate.fail(ErrorKind::Other);
        assert_moved(&world.outcome().await);
        world.settles().await;
        assert_eq!(world.in_use(), to);

        world.moves_unchecked(from).await;
        let gate = stop_moves_at(world.paths.data_dir(), MovePoint::WentBack);
        let (went, ()) = tokio::join!(world.back(), async {
            reached(&gate).await;
            gate.fail(ErrorKind::Other);
        });
        went.unwrap();
        assert_eq!(world.in_use(), to);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
    }
    tokio::join!(both(DATA, FIRST), both(FIRST, DATA));
}

/// Takes back what a `REFUSE` makes the database do.
const ALLOW: &str = "DROP TRIGGER refuse";

#[tokio::test]
async fn a_switch_the_database_refuses() {
    const REFUSE: &str = "CREATE TRIGGER refuse BEFORE UPDATE OF disk_location_id ON instances \
         BEGIN SELECT RAISE(ABORT, 'no'); END";
    async fn refused(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        world.change_database(REFUSE);
        let outcome = world.moves(to).await;
        assert!(
            matches!(outcome, DiskMoveOutcome::Failed { .. }),
            "{outcome:?}"
        );
        world.settles().await;
        world.starts().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);

        world.change_database(ALLOW);
        world.moves_unchecked(to).await;
        world.change_database(REFUSE);
        world.back().await.unwrap_err();
        assert_eq!(world.in_use(), to);
        assert_eq!(world.stamps(from), before);
        world.check();
        let status = world.becomes(|status| status.old_disk.is_some()).await;
        assert!(status.old_disk.unwrap().can_go_back);

        world.change_database(ALLOW);
        world.back().await.unwrap();
        world.settles().await;
        world.starts().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);
    }
    tokio::join!(refused(DATA, FIRST), refused(FIRST, DATA));
}

/// Nobody uses Linux from the copy before the database knows that the original is out of date.
#[tokio::test]
async fn a_start_the_database_does_not_take_note_of() {
    const REFUSE: &str = "CREATE TRIGGER refuse BEFORE UPDATE OF step ON disk_moves \
         WHEN NEW.step = 'removing_old' BEGIN SELECT RAISE(ABORT, 'no'); END";
    async fn unnoted(from: Place, to: Place) -> World {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        world.change_database(REFUSE);
        let outcome = world.moves(to).await;
        assert!(
            matches!(outcome, DiskMoveOutcome::StartFailed { .. }),
            "{outcome:?}"
        );
        start_account(&world.client, "Work").await.unwrap_err();
        assert!(world.daemon.last_vm().is_stopped());
        assert_eq!(world.in_use(), to);
        assert_eq!(world.stamps(from), before);
        world.check();
        world.change_database(ALLOW);
        world
    }
    async fn starts_later() {
        let world = unnoted(DATA, FIRST).await;
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), FIRST);
    }
    async fn goes_back() {
        let world = unnoted(FIRST, DATA).await;
        world.back().await.unwrap();
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), FIRST);
    }
    tokio::join!(starts_later(), goes_back());
}

#[tokio::test]
async fn an_end_the_database_does_not_take_note_of() {
    const REFUSE: &str = "CREATE TRIGGER refuse BEFORE DELETE ON disk_moves \
         BEGIN SELECT RAISE(ABORT, 'no'); END";
    async fn ends(point: MovePoint, stays: Place, other: Place) {
        let mut world = World::new(DATA).await;
        let gate = world.stopped_at(FIRST, point).await;
        world.change_database(REFUSE);
        world.cancel().await;
        gate.go_on();
        world.outcome().await;
        assert_eq!(world.in_use(), stays);
        world.starts().await;

        world.change_database(ALLOW);
        let mut world = world.restarted().await;
        world.settles().await;
        assert_eq!(world.in_use(), stays);
        assert_moved(&world.moves(other).await);
        world.settles().await;
    }
    tokio::join!(
        ends(MovePoint::Copied, DATA, FIRST),
        ends(MovePoint::Confirmed, FIRST, DATA),
    );
}

#[tokio::test]
async fn an_original_that_cannot_be_erased() {
    async fn remains(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let gate = world.stopped_at(to, MovePoint::Erasing).await;
        gate.fail(ErrorKind::PermissionDenied);
        let outcome = world.outcome().await;
        assert!(
            matches!(outcome, DiskMoveOutcome::Moved { freed: 0 }),
            "{outcome:?}"
        );
        assert_eq!(world.in_use(), to);
        assert_eq!(world.record(), None);
        world.starts().await;
        let world = world.restarted().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
    }
    tokio::join!(remains(DATA, FIRST), remains(FIRST, DATA));
}
