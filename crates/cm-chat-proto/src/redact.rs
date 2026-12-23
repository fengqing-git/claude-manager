//! The parts of the shared types a viewer receives only with [`Capability::Terminal`] (the local
//! desktop) or, since the phone's second contract version, with [`Capability::FullItems`] (a
//! phone that declared it and was given it; `docs/daemon-chat/remote.md`, 第二期契約).
//! Everything the daemon sends any other viewer goes through `redact_for` first, with that
//! viewer's capabilities; with `terminal` nothing changes.
//!
//! Taken out for the others: a message's `ref`, a field a phone never gets, though the place
//! older items are asked for at (`earlier`, `hb.u-<uuid>`) and the id of a message read from the
//! record (`u-<uuid>`) carry the same uuid; and for a phone without `fullItems`, what Claude
//! thought (the item stays, without its text, so its time still shows); a tool call's input,
//! output and typed detail (its name, target, state and the file change stay, for the one-line
//! summary, and what a call of 駕駛員's tools came to is said in fields of its own, [`CrewCall`]);
//! a slash command's output; a background task's summary; a sub-session card's prompt and folder.
//! A permission card's `detail` stays: it is what a phone is asked to approve. Without
//! [`Capability::SubSessions`] a viewer gets neither what a sub-session card came to nor which
//! messages are sub-sessions' reports.
//! Streamed pieces of thinking are blanked by [`StreamRedaction`], which knows which items they
//! belong to; a phone given `fullItems` keeps those of thinking it was shown streaming. A call of
//! 駕駛員's tools says what it came to in [`CrewCall`] for every viewer without `terminal`, since a
//! phone's stream carries a call's line alone whatever it was given. What the desktop's app
//! shows beside a conversation (a permission card's input, the task panel, usage) is not here at
//! all: it is in [`crate::desktop`], which only the desktop's own stream carries; a phone reads
//! what of it it may through the remote API's own panel.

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

/// Whether a viewer given `granted` receives what [`Capability::FullItems`] lets through.
fn sees_full_items(granted: &[Capability]) -> bool {
    granted.contains(&Capability::FullItems)
}

/// Whether a viewer given `granted` reads what a call of 駕駛員's tools came to whole.
fn sees_crew3(granted: &[Capability]) -> bool {
    granted.contains(&Capability::Crew3)
}

/// What a call of 駕駛員's tools came to, read once, as a viewer reads it.
fn read_crew(call: &mut crate::tool::ToolCall, is_crew3: bool) {
    if call.crew.is_none() {
        call.crew = CrewCall::of(call).map(Box::new);
    }
    if !is_crew3 && let Some(crew) = &mut call.crew {
        crew.for_older_viewer();
    }
}

impl ItemBody {
    /// Whether what was taken out is the item's content, which its plain text then must not
    /// hold either. With `is_full` only a message's `ref` goes.
    fn strip_desktop_fields(&mut self, is_full: bool, is_crew3: bool) -> bool {
        match self {
            ItemBody::User { reference, .. } => {
                *reference = None;
                return false;
            }
            ItemBody::Tool(call) if is_full => {
                read_crew(call, is_crew3);
                return false;
            }
            _ if is_full => return false,
            ItemBody::Thinking {
                text, text_total, ..
            } => {
                text.clear();
                *text_total = None;
            }
            ItemBody::Tool(call) => {
                // Read before what it is read from goes; again is as once.
                read_crew(call, is_crew3);
                call.input = None;
                call.output = None;
                call.output_total = None;
                call.detail = None;
            }
            ItemBody::Command { text, .. } => text.clear(),
            ItemBody::TaskResult { summary, .. } => summary.clear(),
            ItemBody::Card(card) => match &mut card.ask {
                CardAsk::SubSession { prompt, folder, .. } => {
                    prompt.clear();
                    *folder = None;
                }
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// Whether `chat.itemText` may give a viewer given `granted` this item's whole text: the
    /// person's and Claude's words and what a card asks; the desktop, and a phone given
    /// `fullItems`, also get thinking and a tool's output.
    pub fn is_text_for(&self, granted: &[Capability]) -> bool {
        sees_desktop_fields(granted)
            || match self {
                ItemBody::User { .. } | ItemBody::Assistant { .. } => true,
                ItemBody::Card(card) => matches!(
                    card.ask,
                    CardAsk::Permission { .. } | CardAsk::PlanReview { .. }
                ),
                ItemBody::Thinking { .. } | ItemBody::Tool(_) => sees_full_items(granted),
                _ => false,
            }
    }
}

impl ItemBody {
    /// What only a viewer given `subSessions` gets: what a sub-session card came to, and which
    /// messages are sub-sessions' reports. Nothing else changes, so the item stays whole.
    fn strip_sub_session_fields(&mut self) {
        match self {
            ItemBody::User { is_report, .. } => *is_report = false,
            ItemBody::Card(card) => {
                if let CardAsk::SubSession {
                    folder,
                    is_worktree,
                    session,
                    refusal,
                    limit,
                    ..
                } = &mut card.ask
                {
                    *folder = None;
                    *is_worktree = false;
                    *session = None;
                    *refusal = None;
                    *limit = None;
                }
            }
            _ => {}
        }
    }
}

impl ChatItem {
    /// Takes out what a viewer given `granted` does not receive (the module's list).
    pub fn redact_for(&mut self, granted: &[Capability]) {
        if !granted.contains(&Capability::SubSessions) {
            self.body.strip_sub_session_fields();
        }
        if !sees_desktop_fields(granted)
            && self
                .body
                .strip_desktop_fields(sees_full_items(granted), sees_crew3(granted))
        {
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
/// (`textAppended`) kept only for an item it was shown streaming Claude's words, or with
/// `fullItems` thinking. A piece names its item by id alone, so a piece of thinking, or of an
/// item this viewer was not shown (it opened after the item began), goes blank and keeps its
/// `seq`; the item's whole text comes with its `itemChanged` once the block is over. With
/// `terminal` nothing changes.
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
        let is_streaming = match item.body {
            ItemBody::Assistant { is_streaming, .. } => is_streaming,
            ItemBody::Thinking { is_streaming, .. } => {
                is_streaming && sees_full_items(&self.granted)
            }
            _ => false,
        };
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
