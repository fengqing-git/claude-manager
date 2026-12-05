//! Whether a sign-in is so close to its limit that nothing new starts on it (`docs/crew.md`).

use jiff::Timestamp;

use crate::crew::State;
use crate::crew::board::Task;

impl State {
    /// `Some` while a new start of the task is held for its sign-in's usage: until when, as
    /// far as known. A task that started before goes on.
    pub(in crate::crew) fn quota_hold(&self, task: &Task) -> Option<Option<Timestamp>> {
        if task.started_at.is_some() {
            return None;
        }
        self.capacity.quota.of(&self.sign_in(task))
    }
}
