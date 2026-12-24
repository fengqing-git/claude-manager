//! What was entered and is not on Claude Code's record yet. It left the queue and the terminal's
//! box, and the CLI may take seconds to begin with it, as the person's own hooks run first, or
//! the turn of a background task that ended.
//! Should `claude` end meanwhile, nothing else holds the words: they come back first in the
//! queue and wait there for the person, since sent again by themselves they could go twice.

use super::events::prompt_key;
use super::queue::Entry;
use super::reach::holds;

/// What the CLI said of a message since its Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    Nothing,
    /// It took it: the conversation shows it.
    Told,
    /// Not to be known any more: its whole turn may be among what was lost.
    Lost,
}

#[derive(Debug, Clone)]
struct Message {
    /// The person's; what the daemon sent is the daemon's to follow.
    entries: Vec<Entry>,
    /// As it was entered.
    text: String,
    heard: Heard,
    /// Nothing came of it in time. The person's own hooks may still be at it.
    is_late: bool,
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

    fn keys(&self) -> Vec<String> {
        self.entries.iter().map(|entry| entry.key.clone()).collect()
    }
}

/// A message nothing came of in time, which the CLI never told of.
pub(super) struct Unstarted {
    pub(super) text: String,
    pub(super) keys: Vec<String>,
}

/// Oldest first.
#[derive(Debug, Default)]
pub(super) struct Unrecorded(Vec<Message>);

impl Unrecorded {
    /// Something of it still has its time to start a turn.
    pub(super) fn is_awaited(&self) -> bool {
        self.0.iter().any(|message| !message.is_late)
    }

    pub(super) fn entered(&mut self, mut entries: Vec<Entry>, text: &str) {
        entries.retain(|entry| entry.is_person);
        self.0.push(Message {
            entries,
            text: text.to_owned(),
            heard: Heard::Nothing,
            is_late: false,
        });
    }

    /// The CLI took a prompt of the person's: the message `row` holds, else the oldest it said
    /// nothing of yet, since a plugin of theirs may change the words. A late one comes last: the
    /// person may have sent its words again. The keys it was sent under.
    pub(super) fn told(&mut self, row: &str) -> Vec<String> {
        let untold = self
            .0
            .iter_mut()
            .filter(|message| message.heard == Heard::Nothing);
        let Some(message) = untold.min_by_key(|message| (!message.is_in(row), message.is_late))
        else {
            return Vec::new();
        };
        message.heard = Heard::Told;
        message.keys()
    }

    /// Whether it took them is not to be known any more.
    pub(super) fn all_lost(&mut self) {
        for message in &mut self.0 {
            message.heard = Heard::Lost;
        }
    }

    /// The record holds `row`.
    pub(super) fn recorded(&mut self, row: &str) {
        if let Some(at) = self.0.iter().position(|message| message.is_in(row)) {
            self.0.remove(at);
        }
    }

    /// A turn begins once the record holds its prompt, which the CLI told of before. One it told
    /// nothing before is another's: a background task's end starts its own. Whatever begins, a
    /// late message is behind it.
    pub(super) fn turn_started(&mut self) {
        self.0
            .retain(|message| message.heard == Heard::Nothing && !message.is_late);
    }

    /// Nothing came of them in time: those the CLI never told of, each once. All but what may have
    /// had its turn are kept until one begins, should `claude` end before.
    pub(super) fn give_up(&mut self) -> Vec<Unstarted> {
        self.0.retain(|message| message.heard != Heard::Lost);
        let mut untold = Vec::new();
        for message in self.0.iter_mut().filter(|message| !message.is_late) {
            message.is_late = true;
            if message.heard == Heard::Nothing {
                untold.push(Unstarted {
                    text: message.text.clone(),
                    keys: message.keys(),
                });
            }
        }
        untold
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
