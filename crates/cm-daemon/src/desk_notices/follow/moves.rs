//! How the moves of accounts' Linux disks ended, each told until somebody saw it or it is out of
//! date.

use std::collections::HashSet;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{DeskNoticeEnd, DiskMoveEnded, DiskMoveOutcome, Event, InstanceState, InstanceView};
use jiff::Timestamp;

use crate::desk_notices::card::Owner;
use crate::desk_notices::{NoticeWindow, moves};

pub(super) struct Follower {
    window: Arc<NoticeWindow>,
    /// The path of the place that people know by name.
    default_place: String,
    /// The accounts whose state says that they move.
    moving: HashSet<InstanceId>,
    /// Those that did not start once their disk was at its new place.
    not_started: HashSet<InstanceId>,
    /// Those with a card about their last move.
    told: HashSet<InstanceId>,
}

impl Follower {
    pub(super) fn new(window: Arc<NoticeWindow>, default_place: String) -> Self {
        Self {
            window,
            default_place,
            moving: HashSet::new(),
            not_started: HashSet::new(),
            told: HashSet::new(),
        }
    }

    /// Every account as it is now: as the daemon starts, and after events were missed.
    pub(super) fn all(&mut self, views: &[InstanceView]) {
        let here: HashSet<InstanceId> = views.iter().map(|view| view.instance.id).collect();
        self.moving.retain(|id| here.contains(id));
        let gone: Vec<InstanceId> = self.told.difference(&here).copied().collect();
        for id in gone {
            self.over(id);
        }
        for view in views {
            self.state(view.instance.id, &view.status.state);
        }
    }

    pub(super) fn hear(&mut self, event: &Event) {
        match event {
            Event::DiskMoveEnded(ended) => self.ended(ended),
            Event::InstanceStatus(changed) => self.state(changed.instance, &changed.status.state),
            Event::InstanceChanged(view) => self.state(view.instance.id, &view.status.state),
            Event::InstanceRemoved(removed) => {
                self.moving.remove(&removed.id);
                self.over(removed.id);
            }
            _ => {}
        }
    }

    fn ended(&mut self, ended: &DiskMoveEnded) {
        let id = ended.instance;
        if matches!(ended.outcome, DiskMoveOutcome::StartFailed { .. }) {
            self.not_started.insert(id);
        } else {
            self.not_started.remove(&id);
        }
        let card = moves::ended(ended, &self.default_place, Timestamp::now());
        if card.is_some() {
            self.told.insert(id);
        } else {
            self.told.remove(&id);
        }
        let cards = card.into_iter().collect();
        self.window
            .set(&Owner::DiskMove(id), cards, |_| DeskNoticeEnd::Over);
    }

    fn state(&mut self, id: InstanceId, state: &InstanceState) {
        // The state may go on saying so for a moment after the end was told: only a move that
        // begins makes the last one's end old.
        let begins = if matches!(state, InstanceState::Moving { .. }) {
            self.moving.insert(id)
        } else {
            self.moving.remove(&id);
            false
        };
        let starts = matches!(state, InstanceState::Running) && self.not_started.contains(&id);
        if begins || starts {
            self.over(id);
        }
    }

    fn over(&mut self, id: InstanceId) {
        self.told.remove(&id);
        self.not_started.remove(&id);
        self.window.clear(&Owner::DiskMove(id), DeskNoticeEnd::Over);
    }
}

#[cfg(test)]
#[path = "moves_tests.rs"]
mod tests;
