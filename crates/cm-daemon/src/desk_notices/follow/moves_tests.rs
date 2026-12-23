use std::time::Duration;

use cm_proto::{
    ApiError, DeskNoticeBody, DeskNoticeGroup, DiskMoveStage, ErrorCode, InstanceStatus,
    SetDeskSight, StatusChanged,
};

use super::super::testing::{Watched, last_left, only};
use super::*;
use crate::connection::ConnectionId;
use crate::desk_notices::samples::{at, instance, view};

const THREE: Duration = Duration::from_secs(3);
const HOME: &str = "/data";
const T7: &str = "/Volumes/T7/Claude Manager Linux";

struct Kit {
    follower: Follower,
    watched: Watched,
}

impl Kit {
    fn new() -> Self {
        let watched = Watched::new();
        let follower = Follower::new(Arc::clone(&watched.window), HOME.to_owned());
        Self { follower, watched }
    }

    fn state(&mut self, state: InstanceState) {
        self.follower
            .hear(&Event::InstanceStatus(Box::new(StatusChanged {
                instance: instance(),
                status: InstanceStatus {
                    state,
                    ..InstanceStatus::stopped(at())
                },
            })));
    }

    fn moving(&mut self) {
        self.state(InstanceState::Moving {
            to: T7.to_owned(),
            stage: DiskMoveStage::Copying,
            stages: vec![DiskMoveStage::Copying],
        });
    }

    fn ended(&mut self, outcome: DiskMoveOutcome) {
        self.follower
            .hear(&Event::DiskMoveEnded(Box::new(DiskMoveEnded {
                instance: instance(),
                from: HOME.to_owned(),
                to: T7.to_owned(),
                outcome,
            })));
    }

    /// The app's window `main` on `connection`, in front or not.
    fn window(&self, connection: ConnectionId, is_front: bool) {
        self.watched.window.see(
            connection,
            SetDeskSight {
                window: "main".to_owned(),
                is_front,
                ..SetDeskSight::default()
            },
        );
    }
}

fn error(code: ErrorCode) -> ApiError {
    ApiError::new(code, "no")
}

#[tokio::test(start_paused = true)]
async fn a_finished_move_is_told_once_nobody_has_the_app_in_front() {
    let mut kit = Kit::new();
    kit.moving();
    kit.ended(DiskMoveOutcome::Moved { freed: 7 });
    let list = kit.watched.after(THREE).await;
    let notice = only(&list);
    assert_eq!(notice.group, DeskNoticeGroup::Finished);
    assert!(notice.stays_secs.is_some());
    assert_eq!(notice.brief.what, "finished moving its sandbox");
}

/// The window itself says how it ended.
#[tokio::test(start_paused = true)]
async fn with_the_app_in_front_there_is_no_card_and_coming_back_to_it_ends_one() {
    let mut kit = Kit::new();
    let app = ConnectionId::next();
    kit.window(app, true);
    kit.ended(DiskMoveOutcome::Moved { freed: 7 });
    assert!(kit.watched.after(THREE).await.notices.is_empty());
    kit.window(app, false);
    assert!(kit.watched.after(THREE).await.notices.is_empty());

    kit.ended(DiskMoveOutcome::Failed {
        error: error(ErrorCode::DiskMoveFailed),
    });
    assert_eq!(kit.watched.after(THREE).await.notices.len(), 1);
    kit.window(app, true);
    let list = kit.watched.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Seen));
}

/// It was closed as the move ended, so nothing in it tells of that.
#[tokio::test(start_paused = true)]
async fn an_app_opened_afterwards_still_gets_the_card() {
    let mut kit = Kit::new();
    kit.ended(DiskMoveOutcome::Failed {
        error: error(ErrorCode::DiskMoveFailed),
    });
    kit.window(ConnectionId::next(), true);
    let list = kit.watched.after(THREE).await;
    assert_eq!(only(&list).body, DeskNoticeBody::DiskNotMoved { why: None });
}

/// The state and the end are told apart, in either order.
#[tokio::test(start_paused = true)]
async fn what_went_wrong_stays_until_the_account_moves_again() {
    let mut kit = Kit::new();
    kit.moving();
    kit.ended(DiskMoveOutcome::Failed {
        error: error(ErrorCode::DiskMoveFailed),
    });
    kit.moving();
    kit.state(InstanceState::Stopped);
    kit.state(InstanceState::Running);
    let list = kit.watched.after(Duration::from_secs(3600)).await;
    assert_eq!(only(&list).group, DeskNoticeGroup::Failed);
    kit.moving();
    let list = kit.watched.now().await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

#[tokio::test(start_paused = true)]
async fn an_account_that_starts_after_all_has_no_card_left() {
    let mut kit = Kit::new();
    kit.moving();
    kit.ended(DiskMoveOutcome::StartFailed {
        error: error(ErrorCode::VmStartFailed),
    });
    kit.state(InstanceState::Failed {
        error: error(ErrorCode::VmStartFailed),
    });
    let list = kit.watched.after(THREE).await;
    assert_eq!(only(&list).body, DeskNoticeBody::DiskNotStarted);
    kit.state(InstanceState::Running);
    assert!(kit.watched.now().await.notices.is_empty());
}

/// It was deleted while events were missed.
#[tokio::test(start_paused = true)]
async fn an_account_that_is_gone_unheard_takes_its_card_along() {
    for outcome in [
        DiskMoveOutcome::Failed {
            error: error(ErrorCode::DiskMoveFailed),
        },
        DiskMoveOutcome::StartFailed {
            error: error(ErrorCode::VmStartFailed),
        },
    ] {
        let mut kit = Kit::new();
        kit.moving();
        kit.ended(outcome);
        assert_eq!(kit.watched.after(THREE).await.notices.len(), 1);
        kit.follower
            .all(&[view("Work", InstanceStatus::stopped(at()))]);
        assert_eq!(kit.watched.now().await.notices.len(), 1, "it is there");
        kit.follower.all(&[]);
        let list = kit.watched.now().await;
        assert!(list.notices.is_empty());
        assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
    }
}

#[tokio::test(start_paused = true)]
async fn the_next_end_takes_the_place_of_the_last() {
    let mut kit = Kit::new();
    kit.ended(DiskMoveOutcome::Failed {
        error: error(ErrorCode::DiskMoveFailed),
    });
    kit.watched.after(THREE).await;
    kit.ended(DiskMoveOutcome::Moved { freed: 7 });
    let list = kit.watched.after(THREE).await;
    assert_eq!(only(&list).group, DeskNoticeGroup::Finished);
    kit.ended(DiskMoveOutcome::Cancelled);
    assert!(kit.watched.now().await.notices.is_empty());
}
