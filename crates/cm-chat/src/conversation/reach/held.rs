//! After a turn was stopped the daemon's own messages start none: they wait for the person's next
//! word. Those in the queue are held there until the person sends one, or a turn says something,
//! and so is the one going in. Not so when the turn was only cut short for a message it read just
//! before: nothing else would go on then.
//!
//! Those the CLI had queued by then it makes the next prompt by itself; the plugin knows the words
//! ([`BridgeCommand::OwnWords`]) and ends such a turn before it asks the model, so that they are
//! read with what the person says next. Those the CLI let go of come back into the queue. With a
//! message of the person's on its way the turn it begins is theirs, and goes on.

use super::super::{Conversation, PersonMessages, Request};
use crate::wire::BridgeCommand;

/// Longer words are not told, and not known again.
const MAX_OWN_WORDS_CHARS: usize = 64_000;

impl Conversation {
    pub(super) fn hold_after_stop(&mut self, is_stopped: bool, is_for_message: bool) {
        let is_going = |is_person: bool| {
            let mut going = self.delivery.going().iter();
            going.any(|entry| entry.is_person == is_person)
        };
        let (has_going, has_news_going) = (is_going(true), is_going(false));
        let has_person = self.reach.has_person() || self.queue.has_person();
        let is_held = is_stopped
            && self.person == PersonMessages::AtOnce
            && (!is_for_message || has_person || has_going);
        if is_held {
            if has_news_going && let Some(outgoing) = self.take_out_of_box() {
                self.queue.put_first(outgoing.entries);
            }
            self.queue.hold_daemons();
        }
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
        for handed in self.take_unread() {
            for entry in handed.entries {
                self.queue.push(entry);
            }
        }
        self.queue.hold_daemons();
        // What the person said meanwhile goes.
        self.pump();
    }
}
