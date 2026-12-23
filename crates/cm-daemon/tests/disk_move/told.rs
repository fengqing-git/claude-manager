//! How a move ended, as the app's notice window tells whoever was elsewhere meanwhile
//! (docs/daemon-chat/remote.md〈桌面的通知小窗〉).

use std::io;

use cm_daemon::testing::MovePoint;
use cm_proto::{
    DeskNotice, DeskNoticeBody, DeskNoticeGroup, DeskNoticePlace, DiskMoveFailure, DiskMoveOutcome,
    Event,
};

use super::support::{DATA, FIRST, SECOND, World, assert_failed};

/// The next card about a move, and what it says went wrong.
async fn card(world: &mut World) -> (DeskNotice, Option<DiskMoveOutcome>) {
    let id = world.id;
    world
        .event(|event| {
            let Event::DeskNoticesChanged(list) = event else {
                return None;
            };
            list.notices.into_iter().find_map(|notice| {
                let DeskNoticePlace::DiskMove { instance, trouble } = &notice.opens else {
                    return None;
                };
                assert_eq!(*instance, id);
                let trouble = trouble.clone();
                Some((notice, trouble))
            })
        })
        .await
}

#[tokio::test]
async fn the_notice_window_says_how_a_move_ended() {
    let mut world = World::new(DATA).await;
    let first = world.disks[0].location.path.clone();
    let data = world.paths.data_dir().display().to_string();
    for (place, path, is_default) in [(FIRST, first, false), (DATA, data, true)] {
        let outcome = world.moves(place).await;
        let DiskMoveOutcome::Moved { freed } = outcome else {
            panic!("{outcome:?}");
        };
        let (notice, trouble) = card(&mut world).await;
        assert_eq!(notice.group, DeskNoticeGroup::Finished);
        assert_eq!(trouble, None);
        assert!(notice.stays_secs.is_some());
        let body = DeskNoticeBody::DiskMoved {
            to: path,
            is_default,
            freed,
            is_unchecked: false,
        };
        assert_eq!(notice.body, body);
        world.settles().await;
    }

    let gate = world.stopped_at(SECOND, MovePoint::Copied).await;
    gate.fail(io::ErrorKind::StorageFull);
    let outcome = world.outcome().await;
    assert_failed(&outcome, "target_full");
    let (notice, trouble) = card(&mut world).await;
    assert_eq!(notice.group, DeskNoticeGroup::Failed);
    assert_eq!(trouble, Some(outcome));
    assert_eq!(notice.stays_secs, None);
    let why = Some(DiskMoveFailure::TargetFull);
    assert_eq!(notice.body, DeskNoticeBody::DiskNotMoved { why });
    world.settles().await;
}
