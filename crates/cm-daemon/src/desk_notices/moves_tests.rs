use cm_proto::{ApiError, ErrorCode};

use super::super::samples::{at, instance};
use super::*;

const HOME: &str = "/data";
const T7: &str = "/Volumes/T7/Claude Manager Linux";

fn card(to: &str, outcome: DiskMoveOutcome) -> Option<Card> {
    let end = DiskMoveEnded {
        instance: instance(),
        from: "/elsewhere".to_owned(),
        to: to.to_owned(),
        outcome,
    };
    ended(&end, HOME, at())
}

fn failed(reason: &str) -> DiskMoveOutcome {
    DiskMoveOutcome::Failed {
        error: ApiError::new(ErrorCode::DiskMoveFailed, "it did not move")
            .with_param("reason", reason),
    }
}

#[test]
fn a_finished_move_says_where_the_disk_is_and_leaves_by_itself() {
    let card = card(T7, DiskMoveOutcome::Moved { freed: 7 }).unwrap();
    assert_eq!((card.lasts, card.after), (Lasts::Passing, SEEN_AFTER));
    assert_eq!(card.notice.group, DeskNoticeGroup::Finished);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::DiskMoved {
            to: T7.to_owned(),
            is_default: false,
            freed: 7,
            is_unchecked: false,
        }
    );
    assert_eq!(
        card.notice.opens,
        DeskNoticePlace::DiskMove {
            instance: instance(),
            trouble: None,
        }
    );
    assert_eq!(card.notice.source.account.unwrap().id, instance());
}

#[test]
fn a_move_that_could_not_be_checked_is_finished_all_the_same() {
    let error = ApiError::new(ErrorCode::Busy, "its proxy does not answer");
    let card = card(HOME, DiskMoveOutcome::NotChecked { error }).unwrap();
    assert_eq!(card.notice.group, DeskNoticeGroup::Finished);
    assert_eq!(
        card.notice.body,
        DeskNoticeBody::DiskMoved {
            to: HOME.to_owned(),
            is_default: true,
            freed: 0,
            is_unchecked: true,
        }
    );
}

#[test]
fn what_went_wrong_stays_until_it_is_seen_and_leads_to_the_sheet_that_tells_why() {
    let start = DiskMoveOutcome::StartFailed {
        error: ApiError::new(ErrorCode::VmStartFailed, "it did not start"),
    };
    for (outcome, body) in [
        (
            failed("target_full"),
            DeskNoticeBody::DiskNotMoved {
                why: Some(DiskMoveFailure::TargetFull),
            },
        ),
        (
            failed("something new"),
            DeskNoticeBody::DiskNotMoved { why: None },
        ),
        (start, DeskNoticeBody::DiskNotStarted),
    ] {
        let card = card(T7, outcome.clone()).unwrap();
        assert_eq!(card.lasts, Lasts::UntilSeen);
        assert_eq!(card.notice.stays_secs, None);
        assert_eq!(card.notice.group, DeskNoticeGroup::Failed);
        assert_eq!(card.notice.body, body);
        assert_eq!(
            card.notice.opens,
            DeskNoticePlace::DiskMove {
                instance: instance(),
                trouble: Some(outcome),
            }
        );
    }
}

#[test]
fn a_move_called_off_is_no_news() {
    assert_eq!(card(T7, DiskMoveOutcome::Cancelled), None);
}
