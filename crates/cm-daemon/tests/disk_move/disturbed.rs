//! Moves while something else touches the files: Linux or a person changes the original or the
//! copy, or folders of somebody else are where the copy goes.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_daemon::testing::MovePoint;
use cm_proto::{DiskMoveOutcome, ErrorCode};
use cm_vm::disk::hold_disk;
use uuid::Uuid;

use super::files::{names, spoil};
use super::support::{DATA, FIRST, Place, Places, World, assert_failed, assert_moved};

/// What happens to a copy, and why its move fails then.
type Change = (fn(&Path), &'static str);

/// What is written to the original meanwhile is not lost.
#[tokio::test]
async fn an_original_that_changes() {
    async fn stays(from: Place, to: Place) {
        let mut world = World::new(from).await;
        for (byte, point) in [
            (2, MovePoint::Checking),
            (3, MovePoint::Copying),
            (4, MovePoint::Copied),
            (5, MovePoint::Verified),
        ] {
            let gate = world.stopped_at(to, point).await;
            world.linux_writes(byte);
            gate.go_on();
            assert_failed(&world.outcome().await, "mismatch");
            world.settles().await;
            assert_eq!(world.in_use(), from, "{point:?}");
        }
        world.starts().await;
        assert_moved(&world.moves(to).await);
        world.settles().await;
    }
    tokio::join!(stays(DATA, FIRST), stays(FIRST, DATA));
}

/// One wrong byte, wherever it is, and the copy is not used.
#[tokio::test]
async fn a_copy_that_differs() {
    async fn is_not_used(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        let end = fs::metadata(world.folder(from).join("disk.img"))
            .unwrap()
            .len();
        for (name, offset) in [
            ("disk.img", 0),
            // Nothing was ever written there.
            ("disk.img", 9 << 30),
            ("disk.img", end - 1),
            ("seed.img", 1000),
            ("uefi-vars.fd", 699),
        ] {
            let gate = world.stopped_at(to, MovePoint::Copied).await;
            spoil(&world.staging(to).join(name), offset);
            gate.go_on();
            assert_failed(&world.outcome().await, "mismatch");
            world.settles().await;
            assert_eq!(world.in_use(), from, "{name} at {offset}");
            assert_eq!(world.stamps(from), before);
        }
        world.starts().await;
    }
    tokio::join!(is_not_used(DATA, FIRST), is_not_used(FIRST, DATA));
}

/// Files that came or went since they were compared.
#[tokio::test]
async fn a_copy_that_is_not_complete() {
    async fn is_not_used(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        let changes: [Change; 3] = [
            (
                |copy| fs::remove_file(copy.join("seed.img")).unwrap(),
                "copy",
            ),
            (
                |copy| fs::write(copy.join("disk.img.old"), "").unwrap(),
                "mismatch",
            ),
            (
                |copy| fs::write(copy.join("disk.img"), "short").unwrap(),
                "mismatch",
            ),
        ];
        for (change, reason) in changes {
            let gate = world.stopped_at(to, MovePoint::Renamed).await;
            change(&world.folder(to));
            gate.go_on();
            assert_failed(&world.outcome().await, reason);
            world.settles().await;
            assert_eq!(world.in_use(), from);
            assert_eq!(world.stamps(from), before);
        }
        world.starts().await;
    }
    tokio::join!(is_not_used(DATA, FIRST), is_not_used(FIRST, DATA));
}

/// Somebody else's folder, which says that another move of the account made it if `state` is
/// there.
fn put_theirs(folder: &Path, world: &World, state: Option<&str>) {
    fs::create_dir(folder).unwrap();
    fs::write(folder.join("disk.img"), "theirs").unwrap();
    if let Some(state) = state {
        let marker = serde_json::json!({
            "format": 1,
            "account": world.id,
            "move": Uuid::new_v4(),
            "state": state,
        });
        fs::write(folder.join(".cm-move.json"), marker.to_string()).unwrap();
    }
}

/// Another computer may use a disk too, even with the same accounts, and only a move's own
/// folders are its to delete.
#[tokio::test]
async fn what_is_in_the_way_stays() {
    async fn stays(
        from: Place,
        to: Place,
        folder: fn(&Places, Place) -> PathBuf,
        state: Option<&str>,
    ) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        let theirs = folder(&world, to);
        put_theirs(&theirs, &world, state);
        let there = names(&theirs);

        assert_failed(&world.moves(to).await, "copy");
        assert_eq!(world.record(), None);
        world.starts().await;
        let mut world = world.restarted_after(Places::check).await;
        world.starts().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);
        assert_eq!(names(&theirs), there);
        assert_eq!(fs::read(theirs.join("disk.img")).unwrap(), b"theirs");

        fs::remove_dir_all(&theirs).unwrap();
        assert_moved(&world.moves(to).await);
        world.settles().await;
    }
    tokio::join!(
        stays(DATA, FIRST, Places::folder, None),
        stays(DATA, FIRST, Places::folder, Some("current")),
        stays(DATA, FIRST, Places::staging, Some("copying")),
        stays(FIRST, DATA, Places::folder, None),
        stays(FIRST, DATA, Places::staging, None),
    );
}

/// The folder came while the copy was being made.
#[tokio::test]
async fn what_gets_in_the_way_stays() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let gate = world.stopped_at(FIRST, MovePoint::Verified).await;
    let theirs = world.folder(FIRST);
    put_theirs(&theirs, &world, Some("current"));
    gate.go_on();
    assert_failed(&world.outcome().await, "copy");
    assert_eq!(world.in_use(), DATA);
    assert_eq!(world.stamps(DATA), before);
    assert_eq!(world.record(), None);
    assert!(!world.staging(FIRST).exists());
    assert_eq!(fs::read(theirs.join("disk.img")).unwrap(), b"theirs");
    world.starts().await;
}

/// Only this computer uses its data folder: what a move left there without a record goes, but
/// not before the account's disk is seen elsewhere.
#[tokio::test]
async fn what_earlier_moves_left_in_the_data_folder_makes_way() {
    let mut world = World::new(FIRST).await;
    put_theirs(&world.folder(DATA), &world, Some("left"));
    put_theirs(&world.staging(DATA), &world, Some("copying"));
    assert_moved(&world.moves(DATA).await);
    world.settles().await;
    world.starts().await;

    assert_moved(&world.moves(FIRST).await);
    world.settles().await;
    put_theirs(&world.folder(DATA), &world, Some("left"));
    world.disks[0].disconnect();
    let world = world.restarted_after(Places::check).await;
    let left = world.folder(DATA).join("disk.img");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(left.exists());
    world.disks[0].connect();
    let world = world.restarted_after(Places::check).await;
    world.settles().await;
    world.starts().await;
}

/// A Linux that an earlier daemon left behind may still write to its disk.
#[tokio::test]
async fn a_disk_that_is_still_used() {
    let mut world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let running = hold_disk(&world.folder(DATA)).unwrap().unwrap();
    let outcome = world.moves(FIRST).await;
    let DiskMoveOutcome::Failed { error } = &outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(error.code, ErrorCode::Busy, "{error:?}");
    world.settles().await;
    assert_eq!(world.in_use(), DATA);
    assert_eq!(world.stamps(DATA), before);
    drop(running);

    world.moves_unchecked(FIRST).await;
    let running = hold_disk(&world.folder(FIRST)).unwrap().unwrap();
    let refused = world.back().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Busy, "{refused:?}");
    assert_eq!(world.in_use(), FIRST);
    world.check();
    drop(running);
    world.back().await.unwrap();
    world.starts().await;
    world.settles().await;
    assert_eq!(world.stamps(DATA), before);
}
