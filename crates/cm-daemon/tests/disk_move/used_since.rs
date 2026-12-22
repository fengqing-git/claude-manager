//! The disk an account had before a move, used by another computer before it is deleted. Two
//! computers can share a disk and know the same account, such as after a change to a new one.
//! What the other one wrote is nowhere else, so it stays.

use std::time::Duration;

use super::files::{Contents, contents, write_as_linux};
use super::support::{
    DATA, FIRST, Place, Places, SECOND, World, assert_failed, assert_moved, until,
};

/// The other computer's Linux writes to the original in `place`.
fn used_elsewhere(world: &World, place: Place) -> Contents {
    let folder = world.folder(place);
    write_as_linux(&folder, 99);
    contents(&folder)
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

/// Trying to go back to it must not make it pass for what the move left.
#[tokio::test]
async fn it_stays_when_going_back_to_it_failed() {
    const REFUSE: &str = "CREATE TRIGGER refuse BEFORE UPDATE OF disk_location_id ON instances \
         BEGIN SELECT RAISE(ABORT, 'no'); END";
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
