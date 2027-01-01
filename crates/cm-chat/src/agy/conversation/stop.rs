//! Stopping the turn that runs: the person's stop, one for a message of theirs, and those this
//! app does by itself where `agy` would never come to an end.

use cm_chat_proto::ChatEndReason;

use super::AgyConversation;
use super::timers::Purpose;
use super::turns::CANCELLED;
use crate::agy::{AgyRequest, ours};
use crate::conversation::PersonMessages;
use crate::conversation::tasks::TaskState;

/// `agy` answers a stop in a few hundredths of a second.
const STOP_MS: u64 = 10_000;
const MAX_TRIES: u8 = 2;
/// Where no message is left that `agy` could answer with it.
const UNANSWERED_MS: u64 = 1_000;

/// The later ones say what a stop comes to, whatever it began as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Why {
    /// The model's request failed, and the message that waits behind it is never answered.
    Stuck,
    Message,
    Person,
    Closing,
    /// The service's answers cannot be read.
    Unreadable,
}

#[derive(Debug)]
pub(super) struct Stopping {
    pub(super) why: Why,
    tries: u8,
    /// By the person, who has nothing more to say.
    is_last_word: bool,
}

impl AgyConversation {
    /// The person's stop. One asked for while a message of theirs waits to be read is for that
    /// message, in a conversation where such a message never waits.
    pub(super) fn stop_for_person(&mut self) {
        let has_message = self.turn.is_running() && (self.has_unread() || self.queue.has_person());
        let why = if self.person == PersonMessages::AtOnce && has_message {
            Why::Message
        } else {
            Why::Person
        };
        self.stop(why);
        // The message that began the turn is none that the stop could be for.
        if self.has_persons_next() || self.has_unread() {
            return;
        }
        self.never_again();
        match &mut self.stopping {
            Some(stopping) => stopping.is_last_word = true,
            // No turn runs, as while another program is opened.
            None => self.keep_behind_stop(),
        }
    }

    /// The person stopped it, and said nothing since.
    pub(super) fn is_stopped_by_person(&self) -> bool {
        let stopping = self.stopping.as_ref();
        stopping.is_some_and(|stopping| stopping.is_last_word) && !self.has_persons_next()
    }

    /// The stop is the last the person said: what the app itself says begins no turn before their
    /// next word.
    pub(super) fn keep_behind_stop(&mut self) {
        if self.person == PersonMessages::AtOnce {
            self.queue.hold_daemons();
            self.is_held_for_message = false;
        }
    }

    /// Something of the person's waits, and not for them.
    pub(super) fn has_persons_next(&self) -> bool {
        let mut entries = self.queue.entries().iter();
        let next = entries.find(|entry| entry.is_person);
        next.is_some_and(|entry| !entry.is_failed)
    }

    pub(super) fn stop(&mut self, why: Why) {
        if let Some(stopping) = &mut self.stopping {
            stopping.why = stopping.why.max(why);
            return;
        }
        if !self.turn.is_running() {
            let is_persons = why == Why::Person;
            self.is_stop_wanted |= is_persons && !self.handed.is_empty();
            if !is_persons || !self.is_open() || !self.has_any_behind() {
                return;
            }
            // Nothing else ends what goes on behind, and only once `agy` says that it did may the
            // next message go.
        }
        if self.is_first_unheard() {
            // `agy` may never have it, and it does not go again: also where nobody is left to
            // hear what came of the stop.
            self.keep_words();
            let kept = self.turn.running().map(|running| running.kept.clone());
            if let Some(kept) = kept {
                self.keep_said(kept);
            }
        }
        self.stopping = Some(Stopping {
            why,
            tries: 1,
            is_last_word: false,
        });
        self.ask_to_stop();
        if !self.turn.is_running() {
            // `agy` ends them at once, and says so of none.
            self.subagents_are(TaskState::Stopped);
        }
    }

    fn ask_to_stop(&mut self) {
        self.send_line(ours::cancel(&self.link.session));
        // Its turn does not end while one of these has no answer.
        for line in self.cancel_cards() {
            self.send_line(line);
        }
        let wait = if self.is_unasked() {
            UNANSWERED_MS
        } else {
            STOP_MS
        };
        self.start_timer(Purpose::Stop, wait);
    }

    /// The turn that was to stop was over, and `agy` was at the next one.
    pub(super) fn goes_on_stopping(&mut self, stopping: Option<Stopping>) {
        if stopping.is_some() {
            self.stopping = stopping;
            self.start_timer(Purpose::Stop, STOP_MS);
        }
    }

    pub(super) fn stop_timed_out(&mut self) {
        let is_unasked = self.is_unasked();
        let Some(stopping) = &mut self.stopping else {
            if self.is_closing {
                self.request(AgyRequest::Close);
            }
            return;
        };
        if is_unasked {
            let how = self.how_it_ended(CANCELLED);
            self.finish_turn(how);
            return;
        }
        if stopping.tries < MAX_TRIES && !self.is_closing {
            stopping.tries += 1;
            self.ask_to_stop();
            return;
        }
        if !self.turn.is_running() && !self.is_closing {
            self.stopping = None;
            return;
        }
        // Nobody hears it any more: another program takes the conversation up.
        self.end(ChatEndReason::Exited);
        self.request(AgyRequest::Close);
    }

    /// `Closing`: once nothing of it runs any more the program may go.
    pub(super) fn close(&mut self) {
        if self.is_closing {
            return;
        }
        self.is_closing = true;
        if self.is_open() && self.turn.is_running() {
            self.stop(Why::Closing);
            self.start_timer(Purpose::Stop, STOP_MS);
        } else {
            self.request(AgyRequest::Close);
        }
    }
}
