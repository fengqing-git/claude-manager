//! The disk an account had before a move, used by another computer before it is deleted. Two
//! computers can share a disk and know the same account, such as after a change to a new one.
//! What the other one wrote is nowhere else, so it stays.

use std::fs::{self, File};
use std::io::ErrorKind;
use std::time::{Duration, SystemTime};

use cm_daemon::testing::MovePoint;
use cm_proto::{ApiError, DiskMoveOutcome, ErrorCode, OldDisk, method};
use serde_json::{Value, json};
use uuid::Uuid;

use super::files::{Contents, contents, marked, names, write_as_linux};
use super::support::{
    DATA, FIRST, Place, Places, SECOND, World, assert_failed, assert_moved, until,
};
use crate::common::disks::{start_account, stop_account};

const MARKER: &str = ".cm-move.json";
/// Nothing brings an account back to its original with this.
const REFUSE: &str = "CREATE TRIGGER refuse BEFORE UPDATE OF disk_location_id ON instances \
     BEGIN SELECT RAISE(ABORT, 'no'); END";

/// The other computer's Linux writes to the folder in `place`.
fn used_elsewhere(world: &World, place: Place) -> Contents {
    let folder = world.folder(place);
    // Where the clock for files moves only every few milliseconds, what is written right after
    // the marker would be as old as that.
    std::thread::sleep(Duration::from_millis(20));
    write_as_linux(&folder, 99);
    contents(&folder)
}

/// The same, and that computer says that it started from there. Its clock is wrong: by the files'
/// times nobody used them since the move.
fn noted_elsewhere(world: &World, place: Place) -> Contents {
    let folder = world.folder(place);
    let state = marked(&folder).unwrap();
    fs::write(folder.join(MARKER), in_use(world, &state).to_string()).unwrap();
    write_as_linux(&folder, 99);
    let earlier = SystemTime::now() - Duration::from_secs(3600);
    for name in names(&folder) {
        let file = File::options().write(true).open(folder.join(name));
        file.unwrap().set_modified(earlier).unwrap();
    }
    contents(&folder)
}

/// What a computer has the disk of the account say when it starts from one that another moved.
fn in_use(world: &World, state: &str) -> Value {
    json!({"format": 1, "account": world.id, "move": world.id, "state": state})
}

type Used = fn(&World, Place) -> Contents;

/// What clients show of the original.
async fn shown(world: &World) -> OldDisk {
    world.status().await.old_disk.unwrap()
}

/// The refusal says why, so that nobody has to guess whose files they are.
#[track_caller]
fn assert_theirs(refused: &ApiError) {
    assert_eq!(
        refused.param("reason"),
        Some("used_elsewhere"),
        "{refused:?}"
    );
}

/// Clients hear that another computer used it as soon as this one can tell, and again from the
/// next daemon.
#[tokio::test]
async fn clients_hear_of_it() {
    async fn hear(from: Place, to: Place) {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        assert!(!shown(&world).await.is_used_elsewhere);
        used_elsewhere(&world, from);
        assert_theirs(&world.remove_old().await.unwrap_err());
        let old = shown(&world).await;
        assert!(old.is_used_elsewhere && old.can_go_back, "{old:?}");

        let world = world.restarted_after(|_| ()).await;
        world
            .becomes(|status| {
                status
                    .old_disk
                    .as_ref()
                    .is_some_and(|old| old.is_used_elsewhere)
            })
            .await;
        world.starts().await;
        assert_theirs(&world.remove_old().await.unwrap_err());
        let old = shown(&world).await;
        assert!(old.is_used_elsewhere && !old.can_go_back, "{old:?}");
    }
    tokio::join!(hear(FIRST, DATA), hear(DATA, FIRST));
}

/// The other computer had the disk while the account started from the copy here.
#[tokio::test]
async fn clients_hear_of_it_once_its_place_is_back() {
    let mut world = World::new(FIRST).await;
    world.moves_unchecked(DATA).await;
    used_elsewhere(&world, FIRST);
    world.disks[0].disconnect();
    world.starts().await;
    assert!(!shown(&world).await.is_used_elsewhere);
    world.disks[0].connect();
    world
        .becomes(|status| {
            status
                .old_disk
                .as_ref()
                .is_some_and(|old| old.is_used_elsewhere)
        })
        .await;
}

/// The account can still go back to it, so people have to know before they do. The app asks for
/// the places when it shows the account.
#[tokio::test]
async fn clients_hear_of_it_before_the_account_starts() {
    async fn hear(is_seen_away: bool) {
        let mut world = World::new(FIRST).await;
        world.moves_unchecked(DATA).await;
        used_elsewhere(&world, FIRST);
        if is_seen_away {
            world.disks[0].disconnect();
        }
        assert!(!shown(&world).await.is_used_elsewhere);
        let places = world.client.call::<method::DiskLocationList>(());
        let is_away = places.await.unwrap().locations[0].missing.is_some();
        assert_eq!(is_away, is_seen_away);
        if is_seen_away {
            assert!(!shown(&world).await.is_used_elsewhere);
            world.disks[0].connect();
        }
        let is_told = |old: &OldDisk| old.is_used_elsewhere;
        let status = world
            .becomes(|status| status.old_disk.as_ref().is_some_and(is_told))
            .await;
        assert!(status.old_disk.unwrap().can_go_back);
    }
    tokio::join!(hear(true), hear(false));
}

/// Nobody can look again while its place is away, and nobody else's files become this account's
/// by that.
#[tokio::test]
async fn clients_still_hear_of_it_while_its_place_is_away() {
    let mut world = World::new(FIRST).await;
    world.moves_unchecked(DATA).await;
    used_elsewhere(&world, FIRST);
    assert_theirs(&world.remove_old().await.unwrap_err());
    world.disks[0].disconnect();
    world.starts().await;
    let has_started = |old: &OldDisk| !old.can_go_back;
    let status = world
        .becomes(|status| status.old_disk.as_ref().is_some_and(has_started))
        .await;
    assert!(status.old_disk.unwrap().is_used_elsewhere);
}

#[tokio::test]
async fn it_stays_when_the_account_starts_from_the_copy() {
    async fn stays(from: Place, to: Place) {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        let used = used_elsewhere(&world, from);
        world.starts().await;
        world.remove_old().await.unwrap_err();
        assert_eq!(contents(&world.folder(from)), used);

        let mut world = world.restarted_after(Places::check).await;
        world.starts().await;
        world.remove_old().await.unwrap_err();
        assert_eq!(contents(&world.folder(from)), used);

        // The account can move on, but not to where that is.
        assert_moved(&world.moves(SECOND).await);
        let mut world = world.restarted_after(Places::check).await;
        world.starts().await;
        assert_failed(&world.moves(from).await, "copy");
        assert_eq!(world.in_use(), SECOND);
        world.starts().await;
        assert_eq!(contents(&world.folder(from)), used);
    }
    tokio::join!(stays(FIRST, DATA), stays(DATA, FIRST));
}

/// The person knows, and it is shown no more. That deletes nothing, then or later.
#[tokio::test]
async fn it_stays_once_nobody_is_told_of_it_any_more() {
    async fn stays(from: Place, to: Place) {
        let refused = |answer: Result<(), ApiError>| {
            assert_eq!(answer.unwrap_err().code, ErrorCode::InvalidRequest);
        };
        let mut world = World::new(from).await;
        refused(world.keep_old().await);
        world.moves_unchecked(to).await;
        // What nobody used goes by itself once the account started.
        refused(world.keep_old().await);
        // Its marker is that of an earlier move, whose record is long gone.
        let earlier = json!({
            "format": 1,
            "account": world.id,
            "move": Uuid::new_v4(),
            "state": "current",
        });
        fs::write(world.folder(from).join(MARKER), earlier.to_string()).unwrap();
        let used = used_elsewhere(&world, from);
        assert_theirs(&world.remove_old().await.unwrap_err());
        // The account can still go back to it.
        refused(world.keep_old().await);
        assert!(shown(&world).await.can_go_back);

        world.starts().await;
        let is_over = |old: &OldDisk| old.is_used_elsewhere && !old.can_go_back;
        world
            .becomes(|status| status.old_disk.as_ref().is_some_and(is_over))
            .await;
        world.keep_old().await.unwrap();
        world.becomes(|status| status.old_disk.is_none()).await;
        assert_eq!(world.record(), None);
        assert_eq!(marked(&world.folder(to)), None);
        assert_eq!(contents(&world.folder(from)), used);
        refused(world.keep_old().await);

        let mut world = world.restarted_after(Places::check).await;
        world.starts().await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(world.status().await.old_disk, None);
        assert_eq!(contents(&world.folder(from)), used);
        assert_moved(&world.moves(SECOND).await);
        assert_eq!(contents(&world.folder(from)), used);
        assert!(world.store().disk_leftovers().unwrap().is_empty());
    }
    tokio::join!(stays(FIRST, DATA), stays(DATA, FIRST));
}

/// The other computer had the disk while this one wrote down what to delete there.
#[tokio::test]
async fn it_stays_when_its_place_comes_back() {
    let mut world = World::new(FIRST).await;
    world.moves_unchecked(DATA).await;
    let used = used_elsewhere(&world, FIRST);
    world.disks[0].disconnect();
    world.starts().await;
    assert_moved(&world.moves(SECOND).await);
    let written_down = |world: &World| world.store().disk_leftovers().unwrap().len();
    assert_eq!(written_down(&world), 2);

    world.disks[0].connect();
    let world = world.restarted_after(Places::check).await;
    // Of the two names a copy may have, one is nowhere.
    until(|| written_down(&world) == 1).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(contents(&world.folder(FIRST)), used);
    world.starts().await;
}

/// Nothing is written down to go later, as it never would: nobody is told that it will.
#[tokio::test]
async fn it_stays_when_the_account_is_deleted_while_its_place_is_away() {
    let mut world = World::new(FIRST).await;
    world.moves_unchecked(DATA).await;
    let used = used_elsewhere(&world, FIRST);
    assert_theirs(&world.remove_old().await.unwrap_err());
    let folder = world.folder(FIRST);
    world.disks[0].disconnect();
    world.delete().await.unwrap();
    assert!(world.store().disk_leftovers().unwrap().is_empty());
    world.disks[0].connect();
    assert_eq!(contents(&folder), used);
}

/// Trying to go back to it must not make it pass for what the move left.
#[tokio::test]
async fn it_stays_when_going_back_to_it_failed() {
    async fn stays(from: Place, to: Place) {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        let used = used_elsewhere(&world, from);
        world.change_database(REFUSE);
        world.back().await.unwrap_err();
        world.change_database("DROP TRIGGER refuse");
        assert_eq!(world.in_use(), to);
        world.starts().await;
        world.remove_old().await.unwrap_err();
        assert_eq!(contents(&world.folder(from)), used);
    }
    tokio::join!(stays(FIRST, DATA), stays(DATA, FIRST));
}

/// The account may have it again, with what the other computer wrote, also once deleting it was
/// refused.
#[tokio::test]
async fn going_back_to_it() {
    let mut world = World::new(FIRST).await;
    world.moves_unchecked(DATA).await;
    let used = used_elsewhere(&world, FIRST);
    world.remove_old().await.unwrap_err();
    world.back().await.unwrap();
    assert_eq!(world.in_use(), FIRST);
    world.kept = used;
    world.starts().await;
    world.settles().await;
}

/// Only what the other computer says tells that it used the disk, before and after a restart, when
/// going back to it failed, and once the account is deleted.
#[tokio::test]
async fn it_stays_whatever_the_other_clock_said() {
    let mut world = World::new(FIRST).await;
    world.moves_unchecked(DATA).await;
    let used = noted_elsewhere(&world, FIRST);
    assert_theirs(&world.remove_old().await.unwrap_err());
    assert!(shown(&world).await.is_used_elsewhere);
    world.change_database(REFUSE);
    world.back().await.unwrap_err();
    world.change_database("DROP TRIGGER refuse");
    world.starts().await;
    assert_theirs(&world.remove_old().await.unwrap_err());

    let mut world = world.restarted_after(Places::check).await;
    world.starts().await;
    assert_theirs(&world.remove_old().await.unwrap_err());
    let folder = world.folder(FIRST);
    assert_eq!(contents(&folder), used);
    assert_moved(&world.moves(SECOND).await);
    assert_eq!(contents(&folder), used);
    world.delete().await.unwrap();
    assert_eq!(contents(&folder), used);
}

/// What the other computer does. A disk that was no longer the account's still says so.
#[tokio::test]
async fn a_start_from_a_disk_that_another_computer_moved() {
    let world = World::new(FIRST).await;
    let marker = world.folder(FIRST).join(MARKER);
    let said = || serde_json::from_slice::<Value>(&fs::read(&marker).unwrap()).unwrap();
    for state in ["current", "left"] {
        let moved = json!({
            "format": 1,
            "account": world.id,
            "move": Uuid::new_v4(),
            "state": state,
        });
        fs::write(&marker, moved.to_string()).unwrap();
        for _ in 0..2 {
            start_account(&world.client, "Work").await.unwrap();
            assert_eq!(said(), in_use(&world, state));
            stop_account(&world.client, "Work").await;
        }
    }
    fs::remove_file(&marker).unwrap();
    world.starts().await;
    assert!(!marker.exists(), "nothing was moved there");
}

/// The move gave up when its copy was whole already, and the other computer started from that.
#[tokio::test]
async fn a_copy_stays_too() {
    async fn stays(uses: Used) {
        let mut world = World::new(DATA).await;
        let before = world.stamps(DATA);
        let gate = world.stopped_at(FIRST, MovePoint::Marked).await;
        let used = uses(&world, FIRST);
        gate.fail(ErrorKind::PermissionDenied);
        assert_failed(&world.outcome().await, "copy");
        until(|| world.record().is_none()).await;
        let folder = world.folder(FIRST);
        assert_eq!(contents(&folder), used);

        let mut world = world.restarted_after(Places::check).await;
        world.starts().await;
        assert_failed(&world.moves(FIRST).await, "copy");
        until(|| world.record().is_none()).await;
        assert_eq!(contents(&folder), used);
        assert_eq!(world.stamps(DATA), before);
        world.delete().await.unwrap();
        assert_eq!(contents(&folder), used);
        assert!(world.store().disk_leftovers().unwrap().is_empty());
    }
    tokio::join!(stays(used_elsewhere), stays(noted_elsewhere));
}

/// The other computer had the disk before this one could delete the copy there, and before the
/// account was deleted.
#[tokio::test]
async fn a_copy_stays_when_its_place_comes_back() {
    async fn stays(uses: Used, is_deleted: bool) {
        let mut world = World::new(DATA).await;
        let gate = world.stopped_at(FIRST, MovePoint::Marked).await;
        let (folder, used) = (world.folder(FIRST), uses(&world, FIRST));
        world.disks[0].disconnect();
        gate.fail(ErrorKind::PermissionDenied);
        let outcome = world.outcome().await;
        assert!(
            matches!(outcome, DiskMoveOutcome::Failed { .. }),
            "{outcome:?}"
        );
        assert!(world.record().is_some());
        let written_down = || world.store().disk_leftovers().unwrap().len();
        if is_deleted {
            world.delete().await.unwrap();
            assert_eq!(written_down(), 2);
        }
        world.disks[0].connect();
        if is_deleted {
            // Of the two names a copy may have, one is nowhere.
            until(|| written_down() == 1).await;
        } else {
            until(|| world.record().is_none()).await;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(contents(&folder), used);
    }
    tokio::join!(
        stays(used_elsewhere, false),
        stays(noted_elsewhere, false),
        stays(used_elsewhere, true),
        stays(noted_elsewhere, true),
    );
}

/// Linux here started from the copy and wrote to it, but did not come up.
#[tokio::test]
async fn a_copy_goes_once_the_account_went_back() {
    async fn goes(from: Place, to: Place) {
        let mut world = World::new(from).await;
        world.moves_unchecked(to).await;
        write_as_linux(&world.folder(to), 99);
        world.back().await.unwrap();
        world.settles().await;
        assert_eq!(world.in_use(), from);
        world.starts().await;
    }
    tokio::join!(goes(FIRST, DATA), goes(DATA, FIRST));
}
