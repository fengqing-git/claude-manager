//! After a turn was stopped the daemon's own messages start none: they wait for the person's next
//! word. Those in the queue are held there until the person sends one, or a turn says something.
//! Those the CLI had queued by then it makes the next prompt by itself; the plugin knows the words
//! ([`BridgeCommand::OwnWords`]) and ends such a turn before it asks the model, so that they are
//! read with what the person says next. Those the CLI let go of come back into the queue. With a
//! message of the person's on its way the turn it begins is theirs, and goes on.

use super::super::{Conversation, PersonMessages, Request};
use crate::wire::BridgeCommand;

/// Longer words are not told, and not known again.
const MAX_OWN_WORDS_CHARS: usize = 64_000;

impl Conversation {
    pub(super) fn hold_after_stop(&mut self, is_stopped: bool) {
        let is_held = is_stopped && self.person == PersonMessages::AtOnce;
        if is_held {
            self.queue.hold_daemons();
        }
        let has_person = self.reach.has_person() || self.queue.has_person();
        self.reach.is_stopped = is_held && !has_person;
    }

    /// The daemon's `text` was entered during a turn.
    pub(super) fn tell_own_words(&mut self, text: &str) {
        let is_told =
            self.person == PersonMessages::AtOnce && text.chars().count() <= MAX_OWN_WORDS_CHARS;
        if is_told {
            let text = text.to_owned();
            self.request(Request::Bridge(BridgeCommand::OwnWords { text }));
        }
    }

    /// The CLI has them no more: back in the queue, they wait there.
    pub(super) fn keep_held(&mut self) {
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        for handed in std::mem::take(&mut self.reach.handed) {
            for entry in handed.entries {
                self.queue.push(entry);
            }
        }
        self.queue.hold_daemons();
        // What the person said meanwhile goes.
        self.pump();
    }
}
