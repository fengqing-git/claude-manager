//! A move, or going back on one, that the end of the daemon cuts short at any step. The next
//! daemon lets the account start at once from a disk with everything on it, and clears up.

use std::time::Duration;

use cm_daemon::testing::{MovePoint, stop_moves_at};
use cm_proto::{Event, NoticeCode};

use super::support::{DATA, FIRST, Place, SECOND, World, reached, until};

/// The account keeps the disk it had, of which not a byte changed, and people are told.
async fn undone(from: Place, to: Place, point: MovePoint) {
    let world = World::new(from).await;
    let before = world.stamps(from);
    let _gate = world.stopped_at(to, point).await;
    world.check();

    let mut world = world.restarted().await;
    assert_eq!(world.in_use(), from);
    let place = match to {
        Place::Data => world.paths.data_dir().to_str().unwrap().to_owned(),
        Place::Disk(index) => world.disks[index].location.path.clone(),
    };
    let told = world
        .event(|event| match event {
            Event::Notice(notice) if notice.code == NoticeCode::DiskMoveUnfinished => Some(notice),
            _ => None,
        })
        .await;
    assert_eq!(told.instance, Some(world.id));
    assert_eq!(told.params.get("path"), Some(&place));

    // At once, whatever there is to clear.
    world.starts().await;
    world.settles().await;
    assert_eq!(world.in_use(), from);
    assert_eq!(world.stamps(from), before);
}

async fn undone_both_ways(point: MovePoint) {
    tokio::join!(undone(DATA, FIRST, point), undone(FIRST, DATA, point));
}

#[tokio::test]
async fn before_its_turn() {
    undone_both_ways(MovePoint::Waiting).await;
}

#[tokio::test]
async fn holding_the_disk() {
    undone_both_ways(MovePoint::Holding).await;
}

#[tokio::test]
async fn having_looked_at_the_new_place() {
    undone_both_ways(MovePoint::Checking).await;
}

#[tokio::test]
async fn in_the_middle_of_copying() {
    undone_both_ways(MovePoint::Copying).await;
}

#[tokio::test]
async fn with_everything_copied() {
    undone_both_ways(MovePoint::Copied).await;
}

#[tokio::test]
async fn with_the_copy_compared() {
    undone_both_ways(MovePoint::Verified).await;
}

#[tokio::test]
async fn about_to_name_the_copy() {
    undone_both_ways(MovePoint::Naming).await;
}

#[tokio::test]
async fn with_the_copy_named() {
    undone_both_ways(MovePoint::Renamed).await;
}

#[tokio::test]
async fn right_before_the_switch() {
    undone_both_ways(MovePoint::Marked).await;
}

#[tokio::test]
async fn between_two_disks() {
    tokio::join!(
        undone(FIRST, SECOND, MovePoint::Copying),
        undone(FIRST, SECOND, MovePoint::Marked),
    );
}

/// The account has the copy. The original stays untouched until Linux started from the copy.
async fn kept(from: Place, to: Place) -> World {
    let world = World::new(from).await;
    let before = world.stamps(from);
    let _gate = world.stopped_at(to, MovePoint::Switched).await;
    world.check();

    let world = world.restarted().await;
    assert_eq!(world.in_use(), to);
    world.check();
    let status = world.becomes(|status| status.old_disk.is_some()).await;
    assert!(status.old_disk.unwrap().can_go_back);
    assert_eq!(world.stamps(from), before);
    world
}

#[tokio::test]
async fn right_after_the_switch() {
    async fn started(from: Place, to: Place) {
        let world = kept(from, to).await;
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
        world.becomes(|status| status.old_disk.is_none()).await;
    }
    tokio::join!(started(DATA, FIRST), started(FIRST, DATA));
}

#[tokio::test]
async fn after_the_switch_there_is_a_way_back() {
    async fn went_back(from: Place, to: Place) {
        let world = kept(from, to).await;
        let before = world.stamps(from);
        world.back().await.unwrap();
        assert_eq!(world.in_use(), from);
        world.becomes(|status| status.old_disk.is_none()).await;
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);
    }
    tokio::join!(went_back(DATA, FIRST), went_back(FIRST, DATA));
}

#[tokio::test]
async fn while_linux_starts_from_the_copy() {
    let world = World::new(DATA).await;
    let before = world.stamps(DATA);
    let launches = world.daemon.hypervisor.launches();
    let behavior = |delay| world.daemon.hypervisor.behavior.lock().unwrap().ssh_delay = delay;
    behavior(Duration::from_secs(600));
    world.ask(FIRST).await.unwrap();
    until(|| world.daemon.hypervisor.launches() > launches).await;
    behavior(Duration::ZERO);

    let world = world.restarted().await;
    assert!(world.daemon.last_vm().is_stopped());
    assert_eq!(world.in_use(), FIRST);
    world.check();
    assert_eq!(world.stamps(DATA), before);
    world.starts().await;
    world.settles().await;
    assert_eq!(world.in_use(), FIRST);
}

/// Linux has started from the copy: the original goes without anyone starting it again.
async fn finished(from: Place, to: Place, point: MovePoint) {
    let world = World::new(from).await;
    let _gate = world.stopped_at(to, point).await;
    world.check();

    let world = world.restarted().await;
    assert_eq!(world.in_use(), to);
    world.settles().await;
    assert_eq!(world.in_use(), to);
    world.becomes(|status| status.old_disk.is_none()).await;
    world.starts().await;
}

async fn finished_both_ways(point: MovePoint) {
    tokio::join!(finished(DATA, FIRST, point), finished(FIRST, DATA, point));
}

#[tokio::test]
async fn before_the_original_goes() {
    finished_both_ways(MovePoint::Confirmed).await;
}

#[tokio::test]
async fn with_the_original_in_the_trash() {
    finished_both_ways(MovePoint::Trashed).await;
}

#[tokio::test]
async fn with_the_original_half_erased() {
    finished_both_ways(MovePoint::Erasing).await;
}

/// What clears up after a move is cut short itself.
#[tokio::test]
async fn once_more_while_clearing_up() {
    async fn again(cut: MovePoint, cut_again: MovePoint, stays: Place) {
        let world = World::new(DATA).await;
        let _gate = world.stopped_at(FIRST, cut).await;
        let next = stop_moves_at(world.paths.data_dir(), cut_again);
        let world = world.restarted().await;
        reached(&next).await;
        world.check();

        let world = world.restarted().await;
        assert_eq!(world.in_use(), stays);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), stays);
    }
    tokio::join!(
        again(MovePoint::Copied, MovePoint::Erasing, DATA),
        again(MovePoint::Marked, MovePoint::Erasing, DATA),
        again(MovePoint::Confirmed, MovePoint::Trashed, FIRST),
        again(MovePoint::Confirmed, MovePoint::Erasing, FIRST),
    );
}

/// Going back is cut short at `point`; both disks are whole then.
async fn gone_back(from: Place, to: Place, point: MovePoint) -> World {
    let mut world = World::new(from).await;
    let before = world.stamps(from);
    world.moves_unchecked(to).await;
    let copied = world.stamps(to);
    let gate = stop_moves_at(world.paths.data_dir(), point);
    tokio::select! {
        answer = world.back() => panic!("{answer:?}"),
        () = reached(&gate) => {}
    }
    world.check();
    assert_eq!(world.stamps(from), before);
    assert_eq!(world.stamps(to), copied);
    world.restarted().await
}

#[tokio::test]
async fn before_going_back() {
    async fn stays(from: Place, to: Place) {
        let world = gone_back(from, to, MovePoint::BackMarked).await;
        assert_eq!(world.in_use(), to);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
    }
    tokio::join!(stays(DATA, FIRST), stays(FIRST, DATA));
}

#[tokio::test]
async fn after_going_back() {
    async fn went(from: Place, to: Place, point: MovePoint) {
        let world = gone_back(from, to, point).await;
        assert_eq!(world.in_use(), from);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), from);
    }
    tokio::join!(
        went(DATA, FIRST, MovePoint::WentBack),
        went(FIRST, DATA, MovePoint::WentBack),
        went(DATA, FIRST, MovePoint::BackRecorded),
        went(FIRST, DATA, MovePoint::BackRecorded),
    );
}

/// Within one disk the copy shares its room with the original, and is not compared.
#[tokio::test]
async fn within_one_disk() {
    async fn cut(point: MovePoint, stays: Place) {
        let world = World::on_one_disk(DATA).await;
        let _gate = world.stopped_at(FIRST, point).await;
        world.check();
        let world = world.restarted().await;
        assert_eq!(world.in_use(), stays);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), stays);
    }
    tokio::join!(
        cut(MovePoint::Copied, DATA),
        cut(MovePoint::Renamed, DATA),
        cut(MovePoint::Switched, FIRST),
        cut(MovePoint::Trashed, FIRST),
    );
}
