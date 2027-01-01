//! A message the program was given, and was gone before anybody heard a word of it. The next one
//! gets it once more where the conversation's past does not have it, in the row it stands in
//! already; with the person's stop in between it goes no more, and keeps its words here.

use std::collections::BTreeSet;

use super::AgyConversation;
use super::turns::How;
use crate::agy::attempts::Attempts;
use crate::agy::kept::AgySaid;
use crate::conversation::queue::{Batch, Entry};

/// So many programs were gone with it: the person decides whether another one gets it.
pub(super) const MAX_IN_VAIN: u8 = 2;

impl AgyConversation {
    /// The program had the message that begins the turn, and nobody heard a word of it.
    pub(super) fn is_first_unheard(&self) -> bool {
        let first = self.sent.first();
        first.is_some_and(|sent| !sent.is_steer && !sent.is_heard)
    }

    /// `agy` may have nothing of the message that began the turn, which goes no more.
    pub(super) fn keep_words(&mut self) {
        let words = self.sent.first().map(|sent| sent.words.clone());
        if let Some(running) = self.turn.running_mut() {
            running.kept.words = words.filter(|words| !words.is_empty());
        }
    }

    /// What was to go once more waits for the person, who sends it again.
    pub(super) fn goes_no_more(&mut self) {
        for entry in &mut self.handed {
            entry.in_vain = MAX_IN_VAIN;
        }
    }

    /// The program is gone before it said a word: the turn did not begin yet.
    pub(super) fn goes_again(&mut self) {
        let shown = self.sent.first().filter(|sent| sent.is_shown);
        self.again = shown.map(|sent| (sent.kept.id.clone(), sent.entries.len()));
        self.turn_never_began();
    }

    /// What the program before was given is not in the conversation's past: where it goes again
    /// it is another one.
    pub(super) fn not_in_the_past(&mut self) {
        self.is_stop_wanted &= !self.handed.is_empty();
        let again = self.again.as_ref().map(|(row, _)| row);
        let is_handed = |key: &String| self.handed.iter().any(|entry| entry.key == *key);
        let gone = self.said.iter().filter(|said| {
            !said.is_unheard && Some(&said.id) != again && said.keys.iter().any(is_handed)
        });
        let gone: Vec<AgySaid> = gone.cloned().collect();
        for mut said in gone {
            said.is_unheard = true;
            said.never_read();
            self.keep_said(said);
        }
    }

    /// The past has `told` of what went once more, and nothing of the rest: the same words in it
    /// are another message's from then on.
    pub(super) fn forget_untold(&mut self, told: &BTreeSet<String>) {
        let is_untold =
            |said: &&AgySaid| said.is_unheard && said.has_print() && !told.contains(&said.id);
        let untold: Vec<AgySaid> = self.said.iter().filter(is_untold).cloned().collect();
        for mut said in untold {
            said.never_read();
            self.keep_said(said);
        }
    }

    /// What the program before was given, and this one has nothing of.
    pub(super) fn hand_over_again(&mut self) {
        let mut handed = std::mem::take(&mut self.handed);
        self.is_refused = false;
        let is_stopped = std::mem::take(&mut self.is_stop_wanted);
        let shown = self.again.take();
        let rest = handed.split_off(shown.as_ref().map_or(0, |(_, count)| *count));
        let is_in_vain = |entry: &Entry| entry.in_vain >= MAX_IN_VAIN;
        // What the person said since the stop, or had waiting, takes it along.
        let is_stopped_for_good = is_stopped && !self.queue.has_persons_entry();
        if is_stopped_for_good || rest.iter().any(is_in_vain) {
            self.wait_for_person(rest);
        } else if !rest.is_empty() {
            self.queue.put_back(rest, false);
        }
        let Some((id, _)) = shown else {
            if is_stopped && !self.has_persons_next() {
                self.keep_behind_stop();
            }
            self.pump();
            return;
        };
        let is_given_up = handed.iter().any(is_in_vain);
        let words = handed.iter().map(|entry| entry.text.as_str());
        let batch = Batch {
            text: words.collect::<Vec<_>>().join("\n\n"),
            images: handed
                .iter()
                .flat_map(|entry| entry.images.clone())
                .collect(),
            entries: handed,
        };
        if is_stopped {
            self.never_went(&id, batch.text, How::Stopped);
            if !self.has_persons_next() {
                self.keep_behind_stop();
            }
            self.pump();
        } else if is_given_up {
            // Where it stands nothing came of it. It waits as another one.
            self.never_went(&id, batch.text, How::BrokenOff);
            self.wait_for_person(batch.entries);
            self.pump();
        } else if self.controls.plans_next() && self.may_be_apps(&batch.entries) {
            // It may be turned down now, and must not stand there by then: it goes as another one.
            self.never_went(&id, batch.text, How::BrokenOff);
            self.queue.put_back(batch.entries, false);
            self.pump();
        } else {
            self.hand_over_as(id, batch, true, false);
        }
    }

    /// They go once the person sends them again, or along with what they say next. The app's own
    /// that are not among them wait for nobody.
    fn wait_for_person(&mut self, mut entries: Vec<Entry>) {
        if entries.is_empty() {
            return;
        }
        for entry in &mut entries {
            if entry.is_person && entry.is_next_step {
                self.urgent.push(entry.id.clone());
            }
            entry.is_next_step = false;
        }
        self.queue.put_back(entries, true);
        self.hold_persons();
    }

    /// The message that stands in the conversation as `id` goes no more.
    fn never_went(&mut self, id: &str, words: String, how: How) {
        let Some(mut kept) = self.said.iter().find(|said| said.id == id).cloned() else {
            return;
        };
        if how == How::BrokenOff {
            // These are of the one that waits.
            kept.keys.clear();
        }
        kept.is_unheard = false;
        kept.never_read();
        kept.words = Some(words).filter(|words| !words.is_empty());
        kept.after.clone_from(&self.turn.last_told);
        self.turn.begin(kept, self.now, Attempts::default());
        self.turn.told_from = self.items.get(id).map(|entry| entry.item.order);
        self.finish_turn(how);
    }
}
