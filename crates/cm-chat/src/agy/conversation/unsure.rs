//! What the relay turned down as it could not tell in time whether anything guards a plan. A
//! person sends theirs again. Nobody may be there for what the app itself says, which is tried
//! once more by itself: as the turn that runs is over, and else in a while.

use super::AgyConversation;
use super::timers::Purpose;
use crate::conversation::queue::Entry;

/// The computer has less to do by then.
const AGAIN_MS: u64 = 60_000;

impl AgyConversation {
    pub(super) fn try_later(&mut self, entries: &[Entry]) {
        self.unsure
            .extend(entries.iter().map(|entry| entry.id.clone()));
        self.start_timer(Purpose::Again, AGAIN_MS);
    }

    /// Nobody could tell either whether the conversation, which was to plan, may do so again.
    pub(super) fn look_later(&mut self) {
        if self.may_be_apps(self.queue.entries()) {
            self.start_timer(Purpose::Again, AGAIN_MS);
        }
    }

    pub(super) fn again_is_due(&mut self) {
        if self.controls.has_given_way() {
            self.wants_look();
        }
        self.try_again();
    }

    /// They go in the mode for plans again. What another engine left may be the person's, and
    /// waits for them where they are there, or chose another mode.
    pub(super) fn try_again(&mut self) {
        self.timers.cancel(&Purpose::Again);
        let unsure = std::mem::take(&mut self.unsure);
        if unsure.is_empty() {
            return;
        }
        self.queue.retry_refused();
        let entries = self.queue.entries().iter();
        let mut persons = entries.filter(|entry| entry.is_person).peekable();
        let is_first = persons
            .peek()
            .is_some_and(|entry| unsure.contains(&entry.id));
        let is_nobody_there = persons.all(|entry| self.restored.contains(&entry.id));
        if is_first && is_nobody_there && self.controls.plans_next() {
            self.release();
        }
    }

    /// The person stopped the conversation: nothing goes by itself before the next word.
    pub(super) fn never_again(&mut self) {
        self.timers.cancel(&Purpose::Again);
        self.unsure.clear();
    }

    /// `id` waits only until it is tried again, also with another engine.
    pub(super) fn is_tried_again(&self, id: &String) -> bool {
        self.unsure.contains(id) && self.controls.plans_next()
    }
}
