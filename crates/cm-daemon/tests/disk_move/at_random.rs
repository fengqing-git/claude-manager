//! Moves, starts, unplugged disks and ends of the daemon in random order, which is always the
//! same for a seed. Whatever comes after what, the account's disk is whole, and it starts.

use cm_daemon::testing::{MovePoint, stop_moves_at};
use cm_store::DiskMoveStep;

use super::support::{DATA, PLACES, Place, World, reached};
use crate::common::disks::{start_account, stop_account};

const STEPS: u8 = 40;

#[derive(Debug, Clone, Copy)]
enum Step {
    Move,
    GoBack,
    RemoveOld,
    /// Linux runs and writes something.
    Use,
    Restart,
    Unplug,
}

const USUALLY: [Step; 8] = [
    Step::Move,
    Step::Move,
    Step::Move,
    Step::Move,
    Step::Use,
    Step::Restart,
    Step::Unplug,
    Step::Unplug,
];
/// While Linux has not started from the copy.
const WITH_A_WAY_BACK: [Step; 8] = [
    Step::GoBack,
    Step::GoBack,
    Step::RemoveOld,
    Step::Use,
    Step::Restart,
    Step::Move,
    Step::Unplug,
    Step::Unplug,
];

const POINTS: [MovePoint; 13] = [
    MovePoint::Waiting,
    MovePoint::Holding,
    MovePoint::Checking,
    MovePoint::Copying,
    MovePoint::Copied,
    MovePoint::Verified,
    MovePoint::Naming,
    MovePoint::Renamed,
    MovePoint::Marked,
    MovePoint::Switched,
    MovePoint::Confirmed,
    MovePoint::Trashed,
    MovePoint::Erasing,
];
const POINTS_ON_THE_WAY_BACK: [MovePoint; 3] = [
    MovePoint::BackMarked,
    MovePoint::WentBack,
    MovePoint::BackRecorded,
];

/// `SplitMix64`.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        usize::try_from(mixed % u64::try_from(sides).unwrap()).unwrap()
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[self.roll(from.len())]
    }
}

/// Disks are only unplugged if `with_unplugging`. Without that, nothing may be left in the end.
async fn anything_happens(seed: u64, with_unplugging: bool) {
    let mut dice = Dice(seed);
    let mut world = World::new(dice.pick(&PLACES)).await;
    for number in 2..=STEPS {
        // What the account can go back to.
        let original = world
            .record()
            .filter(|record| record.step == DiskMoveStep::Confirming)
            .map(|record| world.place_of(record.from));
        let steps = match original {
            Some(_) => WITH_A_WAY_BACK,
            None => USUALLY,
        };
        let step = dice.pick(&steps[..if with_unplugging { 8 } else { 6 }]);
        println!("seed {seed}, {number}: {step:?}, {:?}", world.in_use());
        world = match step {
            Step::Move if original.is_none() => moves(world, &mut dice, with_unplugging).await,
            Step::Move => {
                world.ask(DATA).await.unwrap_err();
                world
            }
            Step::GoBack => goes_back(world, &mut dice, original.unwrap()).await,
            Step::RemoveOld => {
                println!("  {:?}", world.remove_old().await);
                world
            }
            Step::Use => {
                if start_account(&world.client, "Work").await.is_ok() {
                    stop_account(&world.client, "Work").await;
                    world.linux_writes(number);
                }
                world
            }
            Step::Restart => world.restarted().await,
            Step::Unplug => {
                unplugs(&world, &mut dice).await;
                world
            }
        };
        world.check();
    }

    for disk in &world.disks {
        if !disk.is_connected() {
            disk.connect();
        }
    }
    let world = world.restarted().await;
    world.starts().await;
    if !with_unplugging {
        world.settles().await;
    }
    world.delete().await.unwrap();
    assert!(world.store().instance(world.id).unwrap().is_none());
    assert!(!world.folder(DATA).exists());
}

/// Takes one of the disks away, or brings back the one that is away.
async fn unplugs(world: &World, dice: &mut Dice) {
    match world.disks.iter().find(|disk| !disk.is_connected()) {
        Some(disk) => {
            disk.connect();
            world.sees_its_disk().await;
        }
        None => world.disks[dice.roll(2)].disconnect(),
    }
}

/// Asks for a move. If it gets to a random point, something happens to it there.
async fn moves(mut world: World, dice: &mut Dice, with_unplugging: bool) -> World {
    let here = world.in_use();
    let others: Vec<_> = PLACES.into_iter().filter(|place| *place != here).collect();
    let to = dice.pick(&others);
    if !world.is_connected(here) || !world.is_connected(to) {
        world.ask(to).await.unwrap_err();
        return world;
    }
    // Without a proxy the account does not start, and the original stays.
    let has_proxy = dice.roll(3) > 0;
    let point = dice.pick(&POINTS[..if has_proxy { 12 } else { 9 }]);
    println!("  to {to:?}, {point:?}, proxy {has_proxy}");
    let gate = stop_moves_at(world.paths.data_dir(), point);
    world.proxy_works(has_proxy);
    world.ask(to).await.unwrap();
    let ended = tokio::select! {
        outcome = world.outcome() => Some(outcome),
        () = reached(&gate) => None,
    };
    if ended.is_some() {
        println!("  {ended:?}");
        gate.go_on();
        world.proxy_works(true);
        return world;
    }

    world.check();
    let what = dice.roll(if with_unplugging { 4 } else { 3 });
    println!("  there, {what}");
    match what {
        0 => {
            let world = world.restarted().await;
            gate.go_on();
            world.proxy_works(true);
            return world;
        }
        1 => world.cancel().await,
        2 => {}
        _ => unplugs(&world, dice).await,
    }
    gate.go_on();
    println!("  {:?}", world.outcome().await);
    world.proxy_works(true);
    world
}

/// Goes back, and every other time the daemon ends on the way.
async fn goes_back(world: World, dice: &mut Dice, original: Place) -> World {
    if !world.is_connected(original) {
        world.back().await.unwrap_err();
        return world;
    }
    if dice.roll(2) == 0 {
        world.back().await.unwrap();
        return world;
    }
    let point = dice.pick(&POINTS_ON_THE_WAY_BACK);
    println!("  cut at {point:?}");
    let gate = stop_moves_at(world.paths.data_dir(), point);
    tokio::select! {
        answer = world.back() => println!("  {answer:?}"),
        () = reached(&gate) => {}
    }
    let world = world.restarted().await;
    gate.go_on();
    world
}

#[tokio::test]
async fn moves_and_ends_of_the_daemon() {
    tokio::join!(anything_happens(1, false), anything_happens(2, false));
}

#[tokio::test]
async fn more_moves_and_ends_of_the_daemon() {
    tokio::join!(anything_happens(3, false), anything_happens(4, false));
}

#[tokio::test]
async fn moves_with_disks_that_come_and_go() {
    tokio::join!(anything_happens(5, true), anything_happens(6, true));
}

#[tokio::test]
async fn more_moves_with_disks_that_come_and_go() {
    tokio::join!(anything_happens(7, true), anything_happens(8, true));
}
