//! Messages whose words the box holds no more and the CLI said nothing of. Most often it took them,
//! and says so in a moment. But its search of the history (Ctrl+R) puts an older prompt in their
//! place, and whoever is at the terminal can empty the box.
//!
//! In a crew's conversation, where nobody may look, one the CLI does not tell of in time goes in
//! anew by itself, [`MAX_ANEW`] times at most. The person is told instead, and looks: sent again
//! theirs could go twice. A plugin that says nothing at all tells nothing of what the CLI took
//! either: while it does not, none goes.

use cm_chat_proto::Timestamp;

use super::Outgoing;
use super::handover::HANDOVER_WAIT_MS;
use crate::conversation::queue::Entry;
use crate::conversation::reach::{ahead_of, holds};
use crate::conversation::timers::Purpose;
use crate::conversation::turn::{later, millis_between};
use crate::conversation::{Conversation, PersonMessages};

/// The CLI has this long at least once the words were seen to be gone.
const TOLD_LATE_MS: u64 = 10_000;
/// It tells of its first prompt once the hooks the person has it run as it starts are over, which
/// it gives ten minutes.
pub(super) const HOOKS_WAIT_MS: u64 = 600_000;
/// How often a crew's message goes in anew by itself.
const MAX_ANEW: u8 = 2;
/// So many are kept in mind.
const MAX_MISSING: usize = 16;

/// Why the box is thought to hold a message's words no more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::conversation) enum Gone {
    /// The next message was entered, which nobody saw there: that one may be the one missing.
    Unseen,
    /// It is empty, or held nothing but the next message.
    Empty,
    /// It holds something else.
    Else,
}

#[derive(Debug, Clone)]
struct Message {
    outgoing: Outgoing,
    is_pasted: bool,
    entered_at: Timestamp,
    /// How much the plugin had said by then, when it did not say what the box holds.
    unseen_at: Option<u64>,
    /// The box may hold them all the same, among others of ours.
    may_stand: bool,
    due: Timestamp,
}

/// Oldest first.
#[derive(Debug, Default)]
pub(super) struct Missing(Vec<Message>);

impl Missing {
    pub(super) fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.0.iter().flat_map(|message| &message.outgoing.entries)
    }

    pub(super) fn bytes(&self) -> usize {
        self.0.iter().map(|message| message.outgoing.bytes()).sum()
    }

    pub(super) fn is_in(&self, row: &str) -> bool {
        self.0
            .iter()
            .any(|message| holds(row, &message.outgoing.text))
    }

    /// The CLI had what `row` holds after all. `ahead` of the message entered last stand those
    /// that one was pasted behind. Their words.
    pub(super) fn told(&mut self, row: &str, mut ahead: Option<String>) -> Vec<String> {
        let mut told = Vec::new();
        for at in (0..self.0.len()).rev() {
            let text = &self.0[at].outgoing.text;
            let rest = ahead.as_deref().and_then(|ahead| ahead_of(ahead, text));
            if rest.is_some() || holds(row, text) {
                ahead = rest.or(ahead);
                told.push(self.0.remove(at).outgoing.text);
            }
        }
        told
    }

    /// Those due by `by`. The plugin `heard` said this much so far.
    fn take_due(&mut self, by: Timestamp, heard: u64) -> Vec<Message> {
        let is_known = |message: &Message| message.unseen_at.is_none_or(|at| heard > at);
        self.0
            .extract_if(.., |message| message.due <= by && is_known(message))
            .collect()
    }

    fn next_due(&self) -> Option<Timestamp> {
        self.0.iter().map(|message| message.due).min()
    }
}

impl Conversation {
    /// The box holds the words of `outgoing` no more, entered at `entered_at`.
    pub(in crate::conversation) fn words_are_gone(
        &mut self,
        outgoing: Outgoing,
        is_pasted: bool,
        entered_at: Timestamp,
        gone: Gone,
    ) {
        let is_tried_out = outgoing
            .entries
            .iter()
            .any(|entry| entry.in_vain >= MAX_ANEW);
        if self.person == PersonMessages::AfterTurn {
            return;
        }
        if is_tried_out {
            if !outgoing.is_only_in_box() {
                self.delivery.own.is_let_go(&outgoing.text, true);
            }
            return;
        }
        let wait = if gone == Gone::Else || self.delivery.has_told {
            HANDOVER_WAIT_MS
        } else {
            HOOKS_WAIT_MS
        };
        let left = wait.saturating_sub(millis_between(entered_at, self.now));
        let due = later(self.now, left.max(TOLD_LATE_MS));
        self.delivery.missing.0.push(Message {
            outgoing,
            is_pasted,
            entered_at,
            unseen_at: (gone == Gone::Unseen).then_some(self.delivery.heard),
            may_stand: gone != Gone::Empty,
            due,
        });
        let more = self.delivery.missing.0.len().saturating_sub(MAX_MISSING);
        self.delivery.missing.0.drain(..more);
        self.wait_for_missing();
    }

    pub(super) fn wait_for_missing(&mut self) {
        match self.delivery.missing.next_due() {
            Some(due) => {
                let left = millis_between(self.now, due);
                // Those that are due already wait for the plugin.
                let left = if left == 0 { TOLD_LATE_MS } else { left };
                self.start_timer(Purpose::Missing, left);
            }
            None => self.timers.cancel(Purpose::Missing),
        }
    }

    /// The CLI had its time.
    pub(in crate::conversation) fn missing_due(&mut self) {
        if self.reach.compacting_since().is_some() || self.is_turn_due() {
            // It tells of nothing before that is over.
            self.start_timer(Purpose::Missing, HANDOVER_WAIT_MS);
            return;
        }
        // The clock may have been set back since.
        let by = self.delivery.missing.next_due().unwrap_or(self.now);
        self.missing_go_in(by.max(self.now));
        self.pump();
    }

    /// Those due by `by` go back into the queue, ahead of the others of their kind. Whether any
    /// did.
    pub(super) fn missing_go_in(&mut self, by: Timestamp) -> bool {
        let heard = self.delivery.heard;
        let due = self.delivery.missing.take_due(by, heard);
        let goes_any = !due.is_empty();
        for message in due {
            self.go_in_anew(message);
        }
        self.wait_for_missing();
        goes_any
    }

    fn go_in_anew(&mut self, message: Message) {
        if !message.outgoing.is_only_in_box() {
            self.delivery.own.is_let_go(&message.outgoing.text, false);
        }
        let Outgoing {
            text,
            images,
            mut entries,
        } = message.outgoing;
        self.delivery.unrecorded.forget(&entries);
        self.reach.forget(&entries);
        let sent = &mut self.delivery.sent_images;
        sent.retain(|sent| images.iter().all(|image| image.id != sent.id));
        let late = &mut self.delivery.late;
        if message.may_stand {
            late.may_stand(&text, message.is_pasted, message.entered_at);
        } else {
            late.entered_in_vain(&text);
        }
        for entry in &mut entries {
            entry.in_vain = entry.in_vain.saturating_add(1);
        }
        self.queue.put_first(entries);
    }

    /// What the turn was handed is looked after there once it ended ([`super::super::reach`]).
    pub(super) fn leave_missing_to_reach(&mut self) {
        let reach = &self.reach;
        let missing = &mut self.delivery.missing.0;
        missing.retain(|message| !reach.has_any(&message.outgoing.entries));
        self.wait_for_missing();
    }

    pub(super) fn forget_missing(&mut self) {
        self.delivery.missing = Missing::default();
        self.timers.cancel(Purpose::Missing);
    }
}
