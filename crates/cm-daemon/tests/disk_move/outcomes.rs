//! How moves end while nothing breaks off: done, called off, or gone back on.

use std::fs;

use cm_daemon::testing::MovePoint;
use cm_proto::{DiskMoveOutcome, DiskMoveStage, ErrorCode, InstanceState, InstanceTarget, method};

use super::files::names;
use super::support::{DATA, FIRST, PLACES, Place, SECOND, World, assert_moved, until};
use crate::common::disks::{start_account, stop_account};

#[tokio::test]
async fn everything_comes_along_and_back() {
    async fn there_and_back(mut world: World, there: Place) {
        let here = world.in_use();
        for place in [there, here] {
            assert_moved(&world.moves(place).await);
            assert_eq!(world.status().await.state, InstanceState::Stopped);
            assert_eq!(world.in_use(), place);
            world.settles().await;
            world.starts().await;
        }
    }
    let (first, second, third, fourth) = tokio::join!(
        World::new(DATA),
        World::new(FIRST),
        World::on_one_disk(DATA),
        World::on_one_disk(FIRST),
    );
    tokio::join!(
        there_and_back(first, FIRST),
        there_and_back(second, SECOND),
        there_and_back(third, FIRST),
        there_and_back(fourth, DATA),
    );
}

/// What Linux wrote after one move comes along with the next.
#[tokio::test]
async fn again_and_again() {
    let mut world = World::new(DATA).await;
    for (byte, there) in (2..).zip([FIRST, DATA, FIRST, SECOND, DATA, SECOND, FIRST]) {
        assert_moved(&world.moves(there).await);
        assert_eq!(world.in_use(), there);
        world.starts().await;
        world.linux_writes(byte);
        world.settles().await;
    }
}

#[tokio::test]
async fn calling_a_move_off() {
    async fn called_off(mut world: World, there: Place, points: &[MovePoint]) {
        let here = world.in_use();
        let before = world.stamps(here);
        for point in points {
            let gate = world.stopped_at(there, *point).await;
            world.cancel().await;
            gate.go_on();
            let outcome = world.outcome().await;
            assert_eq!(outcome, DiskMoveOutcome::Cancelled, "{point:?}");
            assert_eq!(world.status().await.state, InstanceState::Stopped);
            world.settles().await;
            assert_eq!(world.in_use(), here);
            assert_eq!(world.stamps(here), before);
        }
        world.starts().await;
    }
    const POINTS: [MovePoint; 6] = [
        MovePoint::Waiting,
        MovePoint::Holding,
        MovePoint::Checking,
        MovePoint::Copying,
        MovePoint::Copied,
        MovePoint::Verified,
    ];
    let (first, second, third) = tokio::join!(
        World::new(DATA),
        World::new(FIRST),
        World::on_one_disk(DATA),
    );
    tokio::join!(
        called_off(first, FIRST, &POINTS),
        called_off(second, DATA, &POINTS),
        called_off(third, FIRST, &[MovePoint::Checking, MovePoint::Copied]),
    );
}

/// Once the copy is about to become the account's disk, the move goes on.
#[tokio::test]
async fn calling_a_move_off_too_late() {
    let mut world = World::new(DATA).await;
    let moves = [
        (MovePoint::Renamed, FIRST),
        (MovePoint::Marked, DATA),
        (MovePoint::Switched, FIRST),
        (MovePoint::Confirmed, DATA),
        (MovePoint::Trashed, FIRST),
    ];
    for (point, there) in moves {
        let gate = world.stopped_at(there, point).await;
        world.cancel().await;
        gate.go_on();
        assert_moved(&world.outcome().await);
        world.settles().await;
        assert_eq!(world.in_use(), there, "{point:?}");
    }
    // Nor is there anything to call off now.
    world.cancel().await;
    world.starts().await;
}

#[tokio::test]
async fn a_copy_that_does_not_start() {
    async fn goes_back(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        let gate = world.stopped_at(to, MovePoint::Switched).await;
        let disk = world.folder(to).join("disk.img");
        fs::remove_file(&disk).unwrap();
        gate.go_on();
        let outcome = world.outcome().await;
        let DiskMoveOutcome::StartFailed { error } = &outcome else {
            panic!("{outcome:?}");
        };
        let status = world.status().await;
        let failed = InstanceState::Failed {
            error: error.clone(),
        };
        assert_eq!(status.state, failed);
        assert!(status.old_disk.unwrap().can_go_back);
        assert_eq!(world.stamps(from), before);

        // Trying again neither makes a new disk nor touches the original.
        start_account(&world.client, "Work").await.unwrap_err();
        assert!(!disk.exists());
        assert_eq!(world.stamps(from), before);
        world.ask(from).await.unwrap_err();

        world.back().await.unwrap();
        assert_eq!(world.in_use(), from);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.stamps(from), before);
        assert_moved(&world.moves(to).await);
        world.settles().await;
    }
    tokio::join!(goes_back(DATA, FIRST), goes_back(FIRST, DATA));
}

/// That a proxy is down says nothing about the disk: the original waits for the next start.
#[tokio::test]
async fn a_move_that_could_not_be_checked() {
    async fn unchecked(from: Place, to: Place) -> World {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        world.moves_unchecked(to).await;
        let status = world.status().await;
        assert_eq!(status.state, InstanceState::Stopped);
        assert!(status.old_disk.unwrap().can_go_back);
        // Both may still be wanted.
        let refused = world.ask(from).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::DiskMoveInProgress, "{refused:?}");
        assert_eq!(world.stamps(from), before);
        world.check();
        world
    }
    async fn starts_later(from: Place, to: Place) {
        let world = unchecked(from, to).await;
        world.starts().await;
        world.settles().await;
        world.becomes(|status| status.old_disk.is_none()).await;
        world.back().await.unwrap_err();
        assert_eq!(world.in_use(), to);
    }
    async fn goes_back(from: Place, to: Place) {
        let world = unchecked(from, to).await;
        let before = world.stamps(from);
        world.back().await.unwrap();
        assert_eq!(world.in_use(), from);
        assert_eq!(world.status().await.old_disk, None);
        world.settles().await;
        world.back().await.unwrap_err();
        world.starts().await;
        assert_eq!(world.stamps(from), before);
    }
    async fn is_removed(from: Place, to: Place) {
        let world = unchecked(from, to).await;
        world.remove_old().await.unwrap();
        assert!(!world.folder(from).exists());
        world.settles().await;
        world.back().await.unwrap_err();
        world.remove_old().await.unwrap_err();
        world.starts().await;
        assert_eq!(world.in_use(), to);
    }
    tokio::join!(
        starts_later(DATA, FIRST),
        goes_back(FIRST, DATA),
        is_removed(DATA, FIRST),
        is_removed(FIRST, SECOND),
    );
}

#[tokio::test]
async fn one_account_after_the_other() {
    let mut world = World::new(DATA).await;
    let other = world.other;
    start_account(&world.client, "Other").await.unwrap();
    stop_account(&world.client, "Other").await;
    let gate = world.stopped_at(FIRST, MovePoint::Copying).await;

    let shown = InstanceTarget {
        instance: other.to_string(),
    };
    world.ask_for(other, FIRST).await.unwrap();
    let state = world
        .client
        .call::<method::InstanceGet>(shown.clone())
        .await
        .unwrap()
        .status
        .state;
    let is_waiting = matches!(
        state,
        InstanceState::Moving {
            stage: DiskMoveStage::Waiting,
            ..
        }
    );
    assert!(is_waiting, "{state:?}");
    world
        .client
        .call::<method::InstanceMoveDiskCancel>(shown)
        .await
        .unwrap();
    let outcome = world.outcome_of(other).await;
    assert_eq!(outcome, DiskMoveOutcome::Cancelled);

    world.ask_for(other, FIRST).await.unwrap();
    gate.go_on();
    assert_moved(&world.outcome().await);
    assert_moved(&world.outcome_of(other).await);
    world.settles().await;
    world.starts().await;
    start_account(&world.client, "Other").await.unwrap();
    let used = world.daemon.last_vm().state_dir.canonicalize().unwrap();
    assert_eq!(used, world.disks[0].folder().join(other.to_string()));
}

#[tokio::test]
async fn an_account_that_never_started_only_changes_its_place() {
    let mut world = World::unused(DATA).await;
    let outcome = world.moves(FIRST).await;
    assert_eq!(outcome, DiskMoveOutcome::Moved { freed: 0 });
    assert_eq!(world.in_use(), FIRST);
    assert_eq!(world.record(), None);
    for place in PLACES {
        assert!(!world.folder(place).exists());
        assert!(!world.staging(place).exists());
    }

    start_account(&world.client, "Work").await.unwrap();
    stop_account(&world.client, "Work").await;
    world.linux_writes(1);
    world.starts().await;
    assert_moved(&world.moves(SECOND).await);
    world.settles().await;
}

/// Another computer that uses the disk may have an account with the same id, from the same
/// backup.
#[tokio::test]
async fn an_account_that_never_started_leaves_nothing_behind() {
    let world = World::unused(FIRST).await;
    let theirs = world.folder(FIRST);
    fs::create_dir(&theirs).unwrap();
    fs::write(theirs.join("disk.img"), "theirs").unwrap();
    let _gate = world.stopped_at(DATA, MovePoint::Switched).await;

    let world = world.restarted_after(|_| {}).await;
    assert_eq!(world.in_use(), DATA);
    until(|| world.record().is_none()).await;
    start_account(&world.client, "Work").await.unwrap();
    stop_account(&world.client, "Work").await;
    assert!(world.folder(DATA).join("disk.img").exists());
    assert_eq!(names(&theirs), ["disk.img"]);
    assert_eq!(fs::read(theirs.join("disk.img")).unwrap(), b"theirs");
}
