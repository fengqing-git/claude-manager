//! The parts of the shared types that only a viewer given [`Capability::Terminal`] receives:
//! the local desktop's. Everything the daemon sends any other viewer (a phone) goes through
//! `redact_for` first, with that viewer's capabilities; with `terminal` nothing changes.
//!
//! Taken out for the others: a message's `ref`; what Claude thought (the item stays, without
//! its text, so its time still shows); a tool call's input, output and typed detail (its name,
//! target, state and the file change stay, for the one-line summary, and what a call of 監工's
//! tools came to is said in fields of its own, [`CrewCall`]); a slash command's output;
//! a background task's summary; a sub-session card's prompt. A permission card's `detail` stays:
//! it is what a phone is asked to approve. Streamed pieces of thinking are blanked by
//! [`StreamRedaction`], which knows which items they belong to. What only the desktop shows and
//! must never reach a phone (a permission card's input, the task panel) is not here at all: it
//! is in [`crate::desktop`], which only the desktop's own stream carries.

use std::collections::VecDeque;

use crate::card::CardAsk;
use crate::command::ChatCommandResult;
use crate::crew_call::CrewCall;
use crate::event::{ChatEvent, ChatEventBatch, ChatEventBody, ChatOpened, ChatSnapshot};
use crate::item::{ChatItem, ItemBody};
use crate::list::ChatItemsPage;
use crate::version::Capability;

/// Items streaming words [`StreamRedaction`] remembers at most.
const MAX_STREAMING: usize = 64;

/// Whether a viewer given `granted` receives the desktop's own fields.
pub fn sees_desktop_fields(granted: &[Capability]) -> bool {
    granted.contains(&Capability::Terminal)
}

impl ItemBody {
    /// Whether what was taken out is the item's content, which its plain text then must not
    /// hold either.
    fn strip_desktop_fields(&mut self) -> bool {
        match self {
            ItemBody::User { reference, .. } => {
                *reference = None;
                return false;
            }
            ItemBody::Thinking {
                text, text_total, ..
            } => {
                text.clear();
                *text_total = None;
            }
            ItemBody::Tool(call) => {
                // Read before what it is read from goes; again is as once.
                if call.crew.is_none() {
                    call.crew = CrewCall::of(call).map(Box::new);
                }
                call.input = None;
                call.output = None;
                call.output_total = None;
                call.detail = None;
            }
            ItemBody::Command { text, .. } => text.clear(),
            ItemBody::TaskResult { summary, .. } => summary.clear(),
            ItemBody::Card(card) => match &mut card.ask {
                CardAsk::SubSession { prompt, .. } => prompt.clear(),
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// Whether `chat.itemText` may give a viewer given `granted` this item's whole text: the
    /// person's and Claude's words and what a card asks; the desktop also gets thinking and a
    /// tool's output.
    pub fn is_text_for(&self, granted: &[Capability]) -> bool {
        sees_desktop_fields(granted)
            || match self {
                ItemBody::User { .. } | ItemBody::Assistant { .. } => true,
                ItemBody::Card(card) => matches!(
                    card.ask,
                    CardAsk::Permission { .. } | CardAsk::PlanReview { .. }
                ),
                _ => false,
            }
    }
}

impl ChatItem {
    /// Takes out what a viewer given `granted` does not receive (the module's list).
    pub fn redact_for(&mut self, granted: &[Capability]) {
        if !sees_desktop_fields(granted) && self.body.strip_desktop_fields() {
            self.fallback = None;
        }
    }
}

impl ChatEvent {
    pub fn redact_for(&mut self, granted: &[Capability]) {
        match &mut self.body {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                item.redact_for(granted);
            }
            _ => {}
        }
    }
}

impl ChatEventBatch {
    pub fn redact_for(&mut self, granted: &[Capability]) {
        for event in &mut self.events {
            event.redact_for(granted);
        }
    }
}

impl ChatSnapshot {
    pub fn redact_for(&mut self, granted: &[Capability]) {
        for item in &mut self.items {
            item.redact_for(granted);
        }
    }
}

impl ChatOpened {
    pub fn redact_for(&mut self, granted: &[Capability]) {
        match self {
            ChatOpened::Events { events, .. } => {
                for event in events {
                    event.redact_for(granted);
                }
            }
            ChatOpened::Snapshot(snapshot) => snapshot.redact_for(granted),
            ChatOpened::Unknown => {}
        }
    }
}

impl ChatItemsPage {
    pub fn redact_for(&mut self, granted: &[Capability]) {
        for item in &mut self.items {
            item.redact_for(granted);
        }
    }
}

impl ChatCommandResult {
    pub fn redact_for(&mut self, granted: &[Capability]) {
        if let ChatCommandResult::AlreadyAnswered { item } = self {
            item.redact_for(granted);
        }
    }
}

/// One viewer's redaction of what it is pushed, in order: `redact_for`, and a streamed piece
/// (`textAppended`) kept only for an item it was shown streaming Claude's words. A piece names
/// its item by id alone, so a piece of thinking, or of an item this viewer was not shown (it
/// opened after the item began), goes blank and keeps its `seq`; the item's whole text comes
/// with its `itemChanged` once the block is over. With `terminal` nothing changes.
#[derive(Debug, Clone)]
pub struct StreamRedaction {
    granted: Vec<Capability>,
    streaming: VecDeque<String>,
}

impl StreamRedaction {
    pub fn new(granted: &[Capability]) -> Self {
        Self {
            granted: granted.to_vec(),
            streaming: VecDeque::new(),
        }
    }

    fn is_needed(&self) -> bool {
        !sees_desktop_fields(&self.granted)
    }

    fn saw(&mut self, item: &ChatItem) {
        let is_streaming = matches!(
            item.body,
            ItemBody::Assistant {
                is_streaming: true,
                ..
            }
        );
        self.streaming.retain(|id| *id != item.id);
        if is_streaming {
            if self.streaming.len() >= MAX_STREAMING {
                self.streaming.pop_front();
            }
            self.streaming.push_back(item.id.clone());
        }
    }

    pub fn event(&mut self, event: &mut ChatEvent) {
        if !self.is_needed() {
            return;
        }
        match &mut event.body {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                self.saw(item);
                item.redact_for(&self.granted);
            }
            ChatEventBody::TextAppended { id, text } if !self.streaming.contains(id) => {
                text.clear();
            }
            _ => {}
        }
    }

    pub fn events(&mut self, events: &mut [ChatEvent]) {
        for event in events {
            self.event(event);
        }
    }

    pub fn batch(&mut self, batch: &mut ChatEventBatch) {
        self.events(&mut batch.events);
    }

    /// What a viewer opens with, or is given again after `followed`.
    pub fn opened(&mut self, opened: &mut ChatOpened) {
        if !self.is_needed() {
            return;
        }
        match opened {
            ChatOpened::Events { events, .. } => self.events(events),
            ChatOpened::Snapshot(snapshot) => {
                self.streaming.clear();
                for item in &snapshot.items {
                    self.saw(item);
                }
                snapshot.redact_for(&self.granted);
            }
            ChatOpened::Unknown => {}
        }
    }
}
