//! What was entered and is not on Claude Code's record yet. It left the queue and the terminal's
//! box, and the CLI may take seconds to begin with it, as the person's own hooks run first, or
//! the turn of a background task that ended.
//! Should `claude` end meanwhile, nothing else holds the words: they come back first in the
//! queue. There they wait for the person, since sent again by themselves they could go twice; in
//! a crew's conversation, where twice is better than never, they go by themselves.

use super::events::prompt_key;
use super::queue::Entry;
use super::reach::holds;

/// What the CLI said of a message since its Enter, by how much that tells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Heard {
    #[default]
    Nothing,
    /// Not to be known any more: its whole turn may be among what was lost.
    Lost,
    /// It took it: the conversation shows it.
    Told,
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
    /// Another message's turn began since: the CLI reads it in that one, or begins the next with it.
    is_behind: bool,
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

/// A message nothing came of in time.
pub(super) struct Unstarted {
    pub(super) text: String,
    pub(super) has_images: bool,
    pub(super) keys: Vec<String>,
    /// The CLI told that it took it.
    pub(super) is_told: bool,
}

/// Oldest first.
#[derive(Debug, Default)]
pub(super) struct Unrecorded {
    messages: Vec<Message>,
    /// The record took one of them since the last turn's end: the next turn is that one's.
    has_recorded: bool,
}

impl Unrecorded {
    /// Something of it still has its time to start a turn.
    pub(super) fn is_awaited(&self) -> bool {
        self.messages.iter().any(|message| !message.is_late)
    }

    /// Whether `row` says one that nothing came of in time.
    pub(super) fn is_late_in(&self, row: &str) -> bool {
        let mut late = self.messages.iter().filter(|message| message.is_late);
        late.any(|message| message.is_in(row))
    }

    pub(super) fn entered(&mut self, mut entries: Vec<Entry>, text: &str) {
        entries.retain(|entry| entry.is_person);
        self.messages.push(Message {
            entries,
            text: text.to_owned(),
            heard: Heard::Nothing,
            is_late: false,
            is_behind: false,
        });
    }

    /// The CLI took a prompt of the person's: the messages with the words `told`, else the one
    /// `row` holds, else, if it `may_be_any`, the oldest it said nothing of yet, since a plugin of
    /// theirs may change the words. A late one comes last: the person may have sent its words
    /// again. The keys they were sent under.
    pub(super) fn told(&mut self, row: &str, told: &[String], may_be_any: bool) -> Vec<String> {
        let mut keys = Vec::new();
        for words in told {
            keys.extend(self.tell(|message| (message.text == *words).then_some(false)));
        }
        if keys.is_empty() {
            let is_other = |message: &Message| !message.is_in(row);
            keys = self.tell(|message| {
                let is_other = is_other(message);
                (may_be_any || !is_other).then_some(is_other)
            });
        }
        keys
    }

    /// Of those the CLI said nothing of the first by `rank`, which is none for what it cannot be.
    fn tell(&mut self, rank: impl Fn(&Message) -> Option<bool>) -> Vec<String> {
        let untold = self.messages.iter_mut();
        let ranked = untold
            .filter(|message| message.heard == Heard::Nothing)
            .filter_map(|message| Some(((rank(message)?, message.is_late), message)));
        let Some((_, message)) = ranked.min_by_key(|(rank, _)| *rank) else {
            return Vec::new();
        };
        message.heard = Heard::Told;
        message.keys()
    }

    /// Whether it took them is not to be known any more.
    pub(super) fn all_lost(&mut self) {
        for message in &mut self.messages {
            message.heard = Heard::Lost;
        }
    }

    /// The record holds `row`.
    pub(super) fn recorded(&mut self, row: &str) {
        let mut messages = self.messages.iter();
        if let Some(at) = messages.position(|message| message.is_in(row)) {
            self.messages.remove(at);
            self.has_recorded = true;
        }
    }

    pub(super) fn turn_ended(&mut self) {
        self.has_recorded = false;
    }

    /// The queue has `entries` again, which go in anew.
    pub(super) fn forget(&mut self, entries: &[Entry]) {
        let is_among = |own: &Entry| entries.iter().any(|entry| entry.id == own.id);
        self.messages
            .retain(|message| !message.entries.iter().any(is_among));
    }

    /// A turn begins once the record holds its prompt, which the CLI told of before. One it told
    /// nothing before is another's: a background task's end starts its own. Whatever begins, a
    /// late message is behind it. When the record says whose it is, the others the CLI told of wait
    /// in it for one turn more.
    pub(super) fn turn_started(&mut self) {
        let is_known = std::mem::take(&mut self.has_recorded);
        self.messages.retain_mut(|message| match message.heard {
            Heard::Nothing => !message.is_late,
            _ => is_known && !std::mem::replace(&mut message.is_behind, true),
        });
    }

    /// Nothing came of them in time: each of them once. All but what may have had its turn are kept
    /// until one begins, should `claude` end before.
    pub(super) fn give_up(&mut self) -> Vec<Unstarted> {
        self.messages.retain(|message| message.heard != Heard::Lost);
        let in_time = self.messages.iter_mut().filter(|message| !message.is_late);
        let unstarted = in_time.map(|message| {
            message.is_late = true;
            Unstarted {
                text: message.text.clone(),
                has_images: message.entries.iter().any(|entry| !entry.images.is_empty()),
                keys: message.keys(),
                is_told: message.heard == Heard::Told,
            }
        });
        unstarted.collect()
    }

    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.messages.iter().flat_map(|message| &message.entries)
    }

    pub(super) fn take_entries(&mut self) -> Vec<Entry> {
        std::mem::take(&mut self.messages)
            .into_iter()
            .flat_map(|message| message.entries)
            .collect()
    }

    pub(super) fn bytes(&self) -> usize {
        let texts: usize = self.messages.iter().map(|message| message.text.len()).sum();
        texts + self.entries().map(Entry::bytes).sum::<usize>()
    }
}
