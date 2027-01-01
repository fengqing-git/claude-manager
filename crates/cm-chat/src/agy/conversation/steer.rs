//! Messages for the turn that runs. `agy` takes one at any time; it goes while a tool of the
//! conversation's own is at work, as the model reads it right after, or while the model has
//! nothing to do and only subagents work, as it reads it at once. Until then viewers see it as
//! handed over. In a conversation whose person is answered at once the turn is stopped for one
//! that waits too long, though never for one the model reads already.

use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{QueuedMessage, QueuedStage};

use super::AgyConversation;
use super::send::Sent;
use super::stop::Why;
use super::timers::Purpose;
use crate::conversation::PersonMessages;
use crate::conversation::queue::Entry;

/// Waiting this long for the model: the turn is stopped.
const REACH_MS: u64 = 12_000;
/// While a card waits nothing is done to the turn.
const REACH_AGAIN_MS: u64 = 5_000;

impl AgyConversation {
    /// The turn that runs takes what goes next. Never two at once: of the second nobody would
    /// know where it was read.
    pub(super) fn takes_steer(&self) -> bool {
        // Whether it takes pictures there nobody has tried.
        let has_words_alone = |entry: &Entry| entry.images.is_empty();
        self.queue.is_head_next_step()
            && self.queue.entries().first().is_some_and(has_words_alone)
            && self.sent.len() <= 1
            && self.sent.iter().all(|sent| !sent.is_steer || sent.is_heard)
            && !self.cards.is_waiting()
            && !self.link.is_outdated
            && self.turn.takes_messages()
            && (self.tools.is_at_work() || self.turn.is_resting())
    }

    /// A stop makes the model read nothing any sooner that it reads already, and ends what its
    /// subagents do.
    fn has_waiting(&self) -> bool {
        self.joining().any(|sent| !sent.is_read_at_once)
    }

    fn joining(&self) -> impl Iterator<Item = &Sent> {
        self.sent
            .iter()
            .filter(|sent| sent.is_steer && !sent.is_heard && sent.is_persons())
    }

    /// A message of the person's was handed over and is not read yet.
    pub(super) fn has_unread(&self) -> bool {
        self.joining().next().is_some()
    }

    /// The person's messages that were handed over, as viewers see them.
    pub(super) fn handed_view(&self) -> Vec<QueuedMessage> {
        let stage = if self.stopping.is_some() {
            QueuedStage::Interrupting
        } else {
            QueuedStage::Handed
        };
        let view = |entry: &Entry| QueuedMessage {
            id: entry.id.clone(),
            key: entry.key.clone(),
            text: queue_preview(&entry.text).to_owned(),
            images: entry.images.clone(),
            is_failed: false,
            stage: Some(stage),
        };
        let unread = self
            .joining()
            .chain(self.sent.first().filter(|_| self.is_unread_yet()));
        let unread = unread.flat_map(|sent| &sent.entries);
        // What stands in the conversation waits nowhere else.
        let shown = self.again.as_ref().map_or(0, |(_, count)| *count);
        self.handed
            .iter()
            .skip(shown)
            .chain(unread)
            .filter(|entry| entry.is_person)
            .map(view)
            .collect()
    }

    /// A message the person wants read at once waits for the turn that runs.
    fn waits_for_the_model(&self) -> bool {
        self.person == PersonMessages::AtOnce
            && self.turn.is_running()
            // Nor would that be read any sooner.
            && !self.turn.is_shut()
            && self.stopping.is_none()
            && (self.has_waiting() || self.queue.has_person())
    }

    pub(super) fn watch_reach(&mut self) {
        let is_watched = self.timers.is_waiting(&Purpose::Reach);
        match (self.waits_for_the_model(), is_watched) {
            (true, false) => self.start_timer(Purpose::Reach, REACH_MS),
            (false, true) => self.timers.cancel(&Purpose::Reach),
            _ => {}
        }
    }

    pub(super) fn reach_timed_out(&mut self) {
        if !self.waits_for_the_model() {
            return;
        }
        if self.cards.is_waiting() {
            self.start_timer(Purpose::Reach, REACH_AGAIN_MS);
        } else {
            self.stop(Why::Message);
        }
    }
}
