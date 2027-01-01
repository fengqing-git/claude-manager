//! The timers a conversation asked for, by what each is for. One that is no longer wanted is
//! forgotten here; when it goes off anyway it is ignored.

use std::collections::BTreeMap;

use crate::conversation::TimerId;

/// What a timer is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Purpose {
    /// Streamed text waits this long to be numbered with what follows it.
    Flush,
    /// `agy` has this long to open the conversation, step by step.
    Open,
    /// `agy` has this long to take a mode, a model or an effort.
    Setting,
    /// The relay has this long to say whether this app's plugin is on again.
    Look,
    /// A message with pictures is shown once `agy` had the time to turn them down.
    Show,
    /// Words that look like an error, and no end of the turn behind them.
    Stuck,
    Stop,
    /// A message the person wants read at once has waited long enough.
    Reach,
    /// What was turned down as nobody could tell whether anything guards a plan goes once more.
    Again,
    /// Nothing more comes, and `agy` does not say that the turn is over.
    Quiet,
}

#[derive(Debug, Default)]
pub(super) struct Timers {
    next: u64,
    waiting: BTreeMap<TimerId, Purpose>,
}

impl Timers {
    pub(super) fn start(&mut self, purpose: Purpose) -> TimerId {
        self.next += 1;
        let id = TimerId(self.next);
        self.waiting.insert(id, purpose);
        id
    }

    pub(super) fn is_waiting(&self, purpose: &Purpose) -> bool {
        self.waiting.values().any(|waiting| waiting == purpose)
    }

    /// Forgets every timer for `purpose`.
    pub(super) fn cancel(&mut self, purpose: &Purpose) {
        self.waiting.retain(|_, waiting| waiting != purpose);
    }

    pub(super) fn cancel_all(&mut self) {
        self.waiting.clear();
    }

    /// What a timer that went off was for, once.
    pub(super) fn fire(&mut self, id: TimerId) -> Option<Purpose> {
        self.waiting.remove(&id)
    }
}
