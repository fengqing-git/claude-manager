//! How the move of an account's Linux disk ended (`crate::disk_move`). It takes minutes, so the
//! person is often elsewhere by then; the app's own window tells of it as well.

use cm_proto::{
    DeskNoticeBody, DeskNoticeGroup, DeskNoticePlace, DeskNoticeSource, DiskMoveEnded,
    DiskMoveFailure, DiskMoveOutcome,
};
use jiff::Timestamp;

use super::card::{Card, Lasts, account};
use super::chats::SEEN_AFTER;
use super::sight::About;
use super::text;

/// `ended`, at `at`; nothing of a move the person called off. `default_place` is the path of the
/// place that people know by name.
pub(super) fn ended(ended: &DiskMoveEnded, default_place: &str, at: Timestamp) -> Option<Card> {
    let instance = ended.instance;
    let id = format!("disk_move:{instance}:{}", at.as_millisecond());
    let opens = |trouble| DeskNoticePlace::DiskMove { instance, trouble };
    let moved = |freed, is_unchecked| {
        let body = DeskNoticeBody::DiskMoved {
            to: text::title(&ended.to),
            is_default: ended.to == default_place,
            freed,
            is_unchecked,
        };
        Card::passing(id.clone(), DeskNoticeGroup::Finished, at, body, opens(None))
    };
    let went_wrong = |body| {
        let opens = opens(Some(ended.outcome.clone()));
        let mut card = Card::standing(id.clone(), DeskNoticeGroup::Failed, at, body, opens);
        card.lasts = Lasts::UntilSeen;
        card
    };
    let card = match &ended.outcome {
        DiskMoveOutcome::Moved { freed } => moved(*freed, false),
        DiskMoveOutcome::NotChecked { .. } => moved(0, true),
        DiskMoveOutcome::StartFailed { .. } => went_wrong(DeskNoticeBody::DiskNotStarted),
        DiskMoveOutcome::Failed { error } => went_wrong(DeskNoticeBody::DiskNotMoved {
            why: DiskMoveFailure::of(error),
        }),
        DiskMoveOutcome::Cancelled => return None,
    };
    let source = DeskNoticeSource {
        account: Some(account(instance)),
        ..DeskNoticeSource::default()
    };
    Some(card.of(source, About::told_by_the_app()).after(SEEN_AFTER))
}

#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;
