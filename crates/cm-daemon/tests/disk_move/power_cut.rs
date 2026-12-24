//! What a power cut may take back although the computer took it for written: nothing is deleted
//! as long as that could make the account need it again.

use std::fs;
use std::io::ErrorKind;

use cm_daemon::testing::{MovePoint, fail_flushes_of, stop_moves_at};
use cm_proto::DiskMoveOutcome;

use super::files::{marked, write_as_linux};
use super::support::{DATA, FIRST, Place, World, assert_failed, reached, until};

/// The original stays as long as a power cut could take the switch back.
#[tokio::test]
async fn a_switch_that_does_not_reach_the_disk() {
    async fn stays(from: Place, to: Place) -> World {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        let gate = world.stopped_at(to, MovePoint::Confirmed).await;
        let fault = fail_flushes_of(world.paths.data_dir());
        gate.go_on();
        let outcome = world.outcome().await;
        assert!(
            matches!(outcome, DiskMoveOutcome::Moved { freed: 0 }),
            "{outcome:?}"
        );
        assert_eq!(world.in_use(), to);
        world.starts().await;
        let status = world.becomes(|status| status.old_disk.is_some()).await;
        assert!(!status.old_disk.unwrap().can_go_back);
        world.back().await.unwrap_err();
        world.remove_old().await.unwrap_err();
        assert_eq!(world.in_use(), to);
        assert_eq!(world.stamps(from), before);
        drop(fault);
        world
    }
    async fn goes_on_request(from: Place, to: Place) {
        let world = stays(from, to).await;
        world.remove_old().await.unwrap();
        world.settles().await;
        assert_eq!(world.status().await.old_disk, None);
        assert_eq!(world.in_use(), to);
    }
    async fn goes_after_a_restart(from: Place, to: Place) {
        let world = stays(from, to).await.restarted().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
        world.starts().await;
    }
    tokio::join!(
        goes_on_request(DATA, FIRST),
        goes_after_a_restart(FIRST, DATA),
    );
}

/// A switch that was reported as failed may be in the database's log all the same.
#[tokio::test]
async fn a_copy_stays_until_its_switch_cannot_come_back() {
    async fn stays(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        let gate = world.stopped_at(to, MovePoint::Marked).await;
        let fault = fail_flushes_of(world.paths.data_dir());
        gate.fail(ErrorKind::PermissionDenied);
        assert_failed(&world.outcome().await, "copy");
        assert_eq!(world.in_use(), from);
        assert!(world.folder(to).join("disk.img").exists());
        world.starts().await;

        drop(fault);
        let world = world.restarted().await;
        world.settles().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);
    }
    tokio::join!(stays(DATA, FIRST), stays(FIRST, DATA));
}

/// The way back may be lost too.
#[tokio::test]
async fn a_copy_stays_until_going_back_cannot_be_lost() {
    async fn stays(from: Place, to: Place) {
        let mut world = World::new(from).await;
        let before = world.stamps(from);
        world.moves_unchecked(to).await;
        let fault = fail_flushes_of(world.paths.data_dir());
        world.back().await.unwrap();
        world.starts().await;
        let world = world.restarted().await;
        world.starts().await;
        assert_eq!(world.in_use(), from);
        assert!(world.folder(to).join("disk.img").exists());

        drop(fault);
        let world = world.restarted().await;
        world.settles().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);
    }
    tokio::join!(stays(DATA, FIRST), stays(FIRST, DATA));
}

/// A power cut takes back the switch, which the computer took for written.
#[tokio::test]
async fn a_switch_that_a_power_cut_takes_back() {
    async fn undone(from: Place, to: Place, point: MovePoint) {
        let world = World::new(from).await;
        let before = world.stamps(from);
        let gate = world.stopped_at(to, MovePoint::Marked).await;
        let elsewhere = tempfile::tempdir().unwrap();
        let earlier = elsewhere.path().join("state.db");
        world.change_database(&format!("VACUUM INTO '{}'", earlier.display()));
        let next = stop_moves_at(world.paths.data_dir(), point);
        gate.go_on();
        reached(&next).await;
        assert_eq!(world.in_use(), to);
        if matches!(point, MovePoint::Confirmed) {
            // Linux started from the copy, which does not make it another computer's.
            write_as_linux(&world.folder(to), 99);
        }

        let world = world
            .restarted_after(|places| {
                let database = places.paths.state_db();
                // A new file: what is left of the daemon that ended can still have the old one
                // open in this process, and would keep the next from opening it.
                for file in ["state.db", "state.db-wal", "state.db-shm"] {
                    let _ = fs::remove_file(database.with_file_name(file));
                }
                fs::copy(&earlier, &database).unwrap();
            })
            .await;
        assert_eq!(world.in_use(), from);
        // It may already say that it is the one to go.
        until(|| marked(&world.folder(from)).is_none()).await;
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), from);
        assert_eq!(world.stamps(from), before);
    }
    tokio::join!(
        undone(DATA, FIRST, MovePoint::Switched),
        undone(FIRST, DATA, MovePoint::Switched),
        undone(DATA, FIRST, MovePoint::Confirmed),
        undone(FIRST, DATA, MovePoint::Confirmed),
    );
}

/// A power cut takes back the copy's new name, and maybe what its marker said last.
#[tokio::test]
async fn a_name_that_a_power_cut_takes_back() {
    async fn completed(from: Place, to: Place, said: &str) {
        let world = World::new(from).await;
        let before = world.stamps(from);
        let _gate = world.stopped_at(to, MovePoint::Switched).await;
        let (home, staging) = (world.folder(to), world.staging(to));
        let world = world
            .restarted_after(|_| {
                fs::rename(&home, &staging).unwrap();
                let marker = staging.join(".cm-move.json");
                let text = fs::read_to_string(&marker).unwrap();
                assert!(text.contains("\"current\""), "{text}");
                fs::write(&marker, text.replace("\"current\"", said)).unwrap();
            })
            .await;
        assert_eq!(world.in_use(), to);
        until(|| marked(&home).as_deref() == Some("current")).await;
        world.check();
        assert_eq!(world.stamps(from), before);
        world.starts().await;
        world.settles().await;
        assert_eq!(world.in_use(), to);
    }
    tokio::join!(
        completed(DATA, FIRST, "\"current\""),
        completed(FIRST, DATA, "\"current\""),
        completed(DATA, FIRST, "\"copying\""),
        completed(FIRST, DATA, "\"copying\""),
    );
}
