//! How the conversation says what changed: events numbered into its log as they happen, streamed
//! text merged for a moment first, the derived values only when they change, and requests and
//! timers for the world.

use std::collections::BTreeMap;
use std::time::Duration;

use cm_chat_proto::{ChatEventBody, ChatItem, ItemBody, QueuedMessage, notice};
use serde_json::Value;

use super::AgyConversation;
use super::timers::Purpose;
use crate::agy::{AgyEffects, AgyRequest};
use crate::conversation::TimerId;
use crate::conversation::items::Entry;

/// How long streamed text waits to be merged with the pieces after it.
const FLUSH_MS: u64 = 100;

impl AgyConversation {
    pub(super) fn emit(&mut self, body: ChatEventBody) {
        if let ChatEventBody::TextAppended { id, text } = &body {
            match &mut self.unnumbered {
                Some((_, waiting, pieces)) if waiting == id => {
                    pieces.push_str(text);
                    return;
                }
                _ => {}
            }
            self.flush_text();
            self.unnumbered = Some((self.now, id.clone(), text.clone()));
            self.start_timer(Purpose::Flush, FLUSH_MS);
            return;
        }
        self.flush_text();
        let event = self.log.append(self.now, body);
        self.out.events.push(event);
    }

    /// Numbers the streamed text that waited, as one event.
    pub(super) fn flush_text(&mut self) {
        if let Some((at, id, text)) = self.unnumbered.take() {
            self.timers.cancel(&Purpose::Flush);
            let event = self
                .log
                .append(at, ChatEventBody::TextAppended { id, text });
            self.out.events.push(event);
        }
    }

    pub(super) fn request(&mut self, request: AgyRequest) {
        self.out.requests.push(request);
    }

    pub(super) fn send_line(&mut self, line: Value) {
        self.request(AgyRequest::Send(line));
    }

    pub(super) fn start_timer(&mut self, purpose: Purpose, after_ms: u64) {
        self.timers.cancel(&purpose);
        let id = self.timers.start(purpose);
        self.request(AgyRequest::StartTimer {
            id,
            after: Duration::from_millis(after_ms),
        });
    }

    /// `{prefix}-{n}`, for what lives no longer than this engine.
    pub(super) fn next_item_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}-{}-{}", self.log.epoch(), self.next_id);
        self.next_id += 1;
        id
    }

    /// `id`, or, where another item has that, the next like it.
    pub(super) fn free_id(&self, id: &str) -> String {
        let mut free = id.to_owned();
        let mut count = 2;
        while self.items.contains(&free) {
            free = format!("{id}-{count}");
            count += 1;
        }
        free
    }

    /// Adds an item after everything else, or before it, and tells the viewers.
    pub(super) fn add_entry(&mut self, entry: Entry, is_first: bool) {
        self.touched.insert(entry.item.id.clone());
        let begins_turn = self.begins_turn(&entry);
        let item = self.keep_entry(entry, is_first);
        if !is_first {
            self.note_part(item.order, begins_turn);
        }
        self.emit(ChatEventBody::ItemAdded { item });
    }

    /// Adds an item of the conversation's past: told as one that changed, which every viewer
    /// that does not know it adds, so that nobody takes it for something said just now.
    pub(super) fn add_past_entry(&mut self, entry: Entry) {
        let item = self.keep_entry(entry, false);
        self.emit(ChatEventBody::ItemChanged { item });
    }

    fn keep_entry(&mut self, mut entry: Entry, is_first: bool) -> ChatItem {
        self.flush_text();
        entry.item.order = if is_first { 0 } else { self.log.next() };
        let id = entry.item.id.clone();
        let given = entry.item.clone();
        if is_first {
            self.items.push_front(entry);
        } else {
            self.items.push(entry);
        }
        // As memory bounded it.
        let item = self.items.get(&id).map(|entry| entry.item.clone());
        let item = item.unwrap_or(given);
        self.note_card(&item);
        item
    }

    /// Changes an item and tells the viewers where it is another one then; nothing for an item
    /// memory no longer has.
    pub(super) fn change_item(&mut self, id: &str, change: impl FnOnce(&mut Entry)) {
        let Some(before) = self.items.get(id).map(|entry| entry.item.clone()) else {
            return;
        };
        let Some(item) = self.items.change(id, change) else {
            return;
        };
        if item != before {
            self.touched.insert(id.to_owned());
            self.note_card(&item);
            self.emit(ChatEventBody::ItemChanged { item });
        }
    }

    /// The desktop's state holds the waiting cards' inputs.
    fn note_card(&mut self, item: &ChatItem) {
        if matches!(item.body, ItemBody::Card(_)) {
            self.desktop.revision += 1;
        }
    }

    /// A new item at this moment.
    pub(super) fn add_row(&mut self, id: String, body: ItemBody, fallback: Option<String>) {
        let item = ChatItem {
            id,
            order: 0,
            at: self.now,
            fallback,
            body,
        };
        self.add_entry(Entry::new(item), false);
    }

    /// The one value most notices have, or none where there is nothing to say.
    pub(super) fn add_notice(&mut self, code: &str, detail: &str) {
        let detail = Some(detail).filter(|detail| !detail.is_empty());
        let params = detail.map(|detail| (notice::DETAIL.to_owned(), detail.to_owned()));
        self.add_told_notice(code, params.into_iter().collect(), None);
    }

    /// A notice, with its plain words for a viewer that does not know its code.
    pub(super) fn add_told_notice(
        &mut self,
        code: &str,
        params: BTreeMap<String, String>,
        fallback: Option<String>,
    ) {
        let id = self.next_item_id("notice");
        let body = ItemBody::Notice {
            code: code.to_owned(),
            params,
        };
        self.add_row(id, body, fallback);
    }

    /// The derived values the log has not said yet.
    pub(super) fn refresh(&mut self) {
        if self.is_ended() {
            // An ended log says nothing more.
            return;
        }
        self.tell_values();
    }

    pub(super) fn tell_values(&mut self) {
        self.settle_limit();
        let status = self.status();
        if status != self.shown.status {
            self.shown.status = status.clone();
            self.emit(ChatEventBody::StatusChanged { status });
        }
        let controls = self.controls.view();
        if controls != self.shown.controls {
            self.shown.controls = controls.clone();
            self.emit(ChatEventBody::ControlsChanged { controls });
        }
        let queue = self.queue_view();
        if queue != self.shown.queue {
            self.shown.queue = queue.clone();
            self.emit(ChatEventBody::QueueChanged { queue });
        }
    }

    /// The first events of a log: how the conversation stands.
    pub(super) fn announce(&mut self) {
        let status = self.status();
        self.shown.status = status.clone();
        self.emit(ChatEventBody::StatusChanged { status });
        let controls = self.controls.view();
        self.shown.controls = controls.clone();
        self.emit(ChatEventBody::ControlsChanged { controls });
    }

    /// The person's messages the program was given and nobody read yet, then what waits.
    pub(super) fn queue_view(&self) -> Vec<QueuedMessage> {
        let mut waiting = self.queue.view();
        if self.turn.is_shut() {
            // It waits for the turn's end, unless the person has it told now.
            for entry in &mut waiting {
                entry.stage = None;
            }
        }
        self.handed_view().into_iter().chain(waiting).collect()
    }

    pub(super) fn take_effects(&mut self) -> AgyEffects {
        let out = std::mem::take(&mut self.out);
        AgyEffects {
            events: out.events,
            requests: out.requests,
            reply: None,
            named: out.named,
            titled: out.titled,
            said: out.said,
            past: out.past,
            over: out.over,
            news: out.news,
        }
    }

    pub(super) fn on_timer(&mut self, timer: TimerId) {
        match self.timers.fire(timer) {
            Some(Purpose::Flush) => self.flush_text(),
            Some(Purpose::Open) => self.open_timed_out(),
            Some(Purpose::Setting) => self.setting_timed_out(),
            Some(Purpose::Look) => self.looked(None),
            Some(Purpose::Show) => self.show_sent(),
            Some(Purpose::Stuck) => self.stuck_timed_out(),
            Some(Purpose::Stop) => self.stop_timed_out(),
            Some(Purpose::Reach) => self.reach_timed_out(),
            Some(Purpose::Again) => self.again_is_due(),
            Some(Purpose::Quiet) => self.quiet_has_passed(),
            None => {}
        }
    }
}
