//! After `/clear` the conversation that goes on has no name until its first turn, and its viewers
//! still follow the log of the one that was cleared. Until then that log tells how the next one
//! stands and gives its items, so that a message that waits, or that no turn came of, is seen at
//! once. Once it is named they are its own alone: the one that was cleared is as it was.

use cm_chat_proto::{ChatEvent, ChatEventBody};

use super::items::Entry;
use super::{Conversation, Effects, Shown};

/// The log as `/clear` found it.
#[derive(Debug)]
pub(super) struct BeforeNext {
    shown: Shown,
    /// Its items from this `order` on are the next conversation's.
    from: u64,
}

impl Conversation {
    /// `/clear` ran: from here on the log is the next conversation's to tell in.
    pub(super) fn next_begins(&mut self) {
        self.before_next = Some(BeforeNext {
            shown: self.shown.clone(),
            from: self.log.next(),
        });
    }

    /// The `order` from which the items of this log are the next conversation's, while that has
    /// no name.
    pub(super) fn next_from(&self) -> Option<u64> {
        self.before_next.as_ref().map(|before| before.from)
    }

    /// What the successor did, told to those who follow this log.
    pub(super) fn tell_next(&mut self, theirs: Effects) -> Effects {
        self.show_next_items(&theirs.events);
        self.show_next_standing();
        let mut effects = self.take_effects();
        effects.requests.extend(theirs.requests);
        effects.reply = theirs.reply;
        effects
    }

    /// The items `events` of the successor's tell of, each as it stands now.
    fn show_next_items(&mut self, events: &[ChatEvent]) {
        let (Some(mut from), Some(next)) = (self.next_from(), self.successor.take()) else {
            return;
        };
        let shown = self.items.iter().rev();
        let mut shown = shown.take_while(|entry| entry.item.order >= from);
        if shown.any(|entry| !next.items.contains(&entry.item.id)) {
            // `/clear` ran once more: what was said since the first one went with it.
            self.take_next_items();
            from = self.log.next();
            if let Some(before) = &mut self.before_next {
                before.from = from;
            }
        }
        for event in events {
            let id = match &event.body {
                ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => &item.id,
                ChatEventBody::TextAppended { id, .. } => id,
                _ => continue,
            };
            if let Some(entry) = next.items.get(id) {
                self.show_next_item(from, entry.clone());
            }
        }
        self.successor = Some(next);
    }

    fn show_next_item(&mut self, from: u64, mut entry: Entry) {
        let id = entry.item.id.clone();
        let shown = self.items.get(&id).map(|shown| shown.item.order);
        if let Some(order) = shown {
            // One of the same id that was cleared stays as it was: one id is one row.
            if order >= from {
                entry.item.order = order;
                self.change_item(&id, |shown| *shown = entry);
            }
            return;
        }
        entry.item.order = self.log.next();
        let item = entry.item.clone();
        self.items.push(entry);
        self.note_card(&item);
        self.emit(ChatEventBody::ItemAdded { item });
    }

    /// How the successor stands, where that is not what this log last said.
    pub(super) fn show_next_standing(&mut self) {
        let Some(next) = &self.successor else {
            return;
        };
        let shown = next.shown.clone();
        self.show(shown);
    }

    /// The successor has a name: what this log told of it is its own.
    pub(super) fn next_is_named(&mut self) {
        self.show_next_standing();
        self.take_next_items();
        if let Some(before) = self.before_next.take() {
            self.shown = before.shown;
        }
    }

    /// It never got one: this conversation is the one the viewers know, with what they saw of it.
    pub(super) fn next_is_this(&mut self, next: &Conversation) {
        self.before_next = None;
        self.next_id = next.next_id;
    }

    fn take_next_items(&mut self) {
        if let Some(from) = self.next_from() {
            self.items.drop_from(from);
        }
    }
}
