//! What clients see of a move under way: the account's state and `instance.moveDisk.progress`.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use cm_model::InstanceId;
use cm_proto::{DiskMoveProgress, DiskMoveStage, Event};

use crate::events::EventBus;
use crate::instance::{InstanceHandle, Moving};

/// At most four reports a second, besides one at every change of stage.
const EVERY: Duration = Duration::from_millis(250);

pub(super) const ALL_STAGES: &[DiskMoveStage] = &[
    DiskMoveStage::Waiting,
    DiskMoveStage::Preparing,
    DiskMoveStage::Copying,
    DiskMoveStage::Verifying,
    DiskMoveStage::Switching,
    DiskMoveStage::Confirming,
    DiskMoveStage::RemovingOld,
];
/// The copy shares the original's blocks: there is nothing to read back.
pub(super) const CLONE_STAGES: &[DiskMoveStage] = &[
    DiskMoveStage::Waiting,
    DiskMoveStage::Preparing,
    DiskMoveStage::Copying,
    DiskMoveStage::Switching,
    DiskMoveStage::Confirming,
    DiskMoveStage::RemovingOld,
];
/// The account never started, so there are no files yet.
pub(super) const EMPTY_STAGES: &[DiskMoveStage] = &[
    DiskMoveStage::Waiting,
    DiskMoveStage::Preparing,
    DiskMoveStage::Switching,
];

pub(super) struct Progress {
    events: EventBus,
    handle: InstanceHandle,
    instance: InstanceId,
    to: String,
    state: Mutex<State>,
}

struct State {
    stages: &'static [DiskMoveStage],
    stage: DiskMoveStage,
    done: u64,
    total: u64,
    sent: Instant,
}

impl Progress {
    /// Of a move that waits its turn, which the account's state says already.
    pub(super) fn new(
        events: EventBus,
        handle: InstanceHandle,
        instance: InstanceId,
        to: String,
    ) -> Self {
        Self {
            events,
            handle,
            instance,
            to,
            state: Mutex::new(State {
                stages: ALL_STAGES,
                stage: DiskMoveStage::Waiting,
                done: 0,
                total: 0,
                sent: Instant::now(),
            }),
        }
    }

    /// The stages this move turns out to have; shown with the next one.
    pub(super) fn plan(&self, stages: &'static [DiskMoveStage]) {
        self.state().stages = stages;
    }

    /// Starts `stage`, which handles `total` bytes (0 when unknown).
    pub(super) fn stage(&self, stage: DiskMoveStage, total: u64) {
        let mut state = self.state();
        state.stage = stage;
        state.done = 0;
        state.total = total;
        self.handle.move_on(Moving {
            to: self.to.clone(),
            stage,
            stages: state.stages.to_vec(),
        });
        self.send(&mut state);
    }

    pub(super) fn advance(&self, bytes: u64) {
        let mut state = self.state();
        state.done = state.done.saturating_add(bytes).min(state.total);
        if state.sent.elapsed() >= EVERY {
            self.send(&mut state);
        }
    }

    fn send(&self, state: &mut State) {
        state.sent = Instant::now();
        self.events
            .publish(Event::DiskMoveProgress(DiskMoveProgress {
                instance: self.instance,
                stage: state.stage,
                done: state.done,
                total: state.total,
            }));
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
