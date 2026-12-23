//! What was entered and is not on Claude Code's record yet. It left the queue and the terminal's
//! box, and the CLI may take seconds to begin with it, as the person's own hooks run first, or
//! the turn of a background task that ended.
//! Should `claude` end meanwhile, nothing else holds the words: they come back first in the
//! queue and wait there for the person, since sent again by themselves they could go twice.

use super::events::prompt_key;
use super::queue::Entry;
use super::reach::holds;

#[derive(Debug, Clone)]
struct Message {
    /// The person's; what the daemon sent is the daemon's to follow.
    entries: Vec<Entry>,
    /// As it was entered.
    text: String,
    /// The CLI told of it: the conversation shows it.
    is_told: bool,
}

impl Message {
    /// Whether row `row` holds it. Pictures alone leave a row of nothing but their markers.
    fn is_in(&self, row: &str) -> bool {
        if self.text.is_empty() {
            prompt_key(row).is_empty()
        } else {
            holds(row, &self.text)
        }
    }
}

/// Oldest first.
#[derive(Debug, Default)]
pub(super) struct Unrecorded(Vec<Message>);

impl Unrecorded {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn entered(&mut self, mut entries: Vec<Entry>, text: &str) {
        entries.retain(|entry| entry.is_person);
        self.0.push(Message {
            entries,
            text: text.to_owned(),
            is_told: false,
        });
    }

    /// The CLI took a prompt of the person's: the message `row` holds, else the oldest it said
    /// nothing of yet, since a plugin of theirs may change the words.
    pub(super) fn told(&mut self, row: &str) {
        let is_untold = |message: &Message| !message.is_told;
        let at = self
            .0
            .iter()
            .position(|message| is_untold(message) && message.is_in(row))
            .or_else(|| self.0.iter().position(is_untold));
        if let Some(message) = at.and_then(|at| self.0.get_mut(at)) {
            message.is_told = true;
        }
    }

    /// Whether it took them is not to be known any more.
    pub(super) fn all_told(&mut self) {
        for message in &mut self.0 {
            message.is_told = true;
        }
    }

    /// The record holds `row`.
    pub(super) fn recorded(&mut self, row: &str) {
        if let Some(at) = self.0.iter().position(|message| message.is_in(row)) {
            self.0.remove(at);
        }
    }

    /// A turn begins once the record holds its prompt, which the CLI told of before. One it told
    /// nothing before is another's: a background task's end starts its own.
    pub(super) fn turn_started(&mut self) {
        self.0.retain(|message| !message.is_told);
    }

    /// Nothing came of them in time: the words of those the CLI never told of. What it told of
    /// during a turn waits for that one's next step or its end, however long that takes.
    pub(super) fn give_up(&mut self, is_turn_running: bool) -> Vec<String> {
        let (told, untold): (Vec<_>, Vec<_>) = std::mem::take(&mut self.0)
            .into_iter()
            .partition(|message| message.is_told);
        if is_turn_running {
            self.0 = told;
        }
        untold.into_iter().map(|message| message.text).collect()
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.0.iter().flat_map(|message| &message.entries)
    }

    pub(super) fn take_entries(&mut self) -> Vec<Entry> {
        std::mem::take(&mut self.0)
            .into_iter()
            .flat_map(|message| message.entries)
            .collect()
    }

    pub(super) fn bytes(&self) -> usize {
        let texts: usize = self.0.iter().map(|message| message.text.len()).sum();
        texts + self.entries().map(Entry::bytes).sum::<usize>()
    }
}
