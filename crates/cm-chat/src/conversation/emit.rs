//! How a conversation says what changed: events numbered into its log as they happen, streamed
//! text merged for a moment first, the derived values only when they change, and requests and
//! timers for the world.

use cm_chat_proto::{ChatEventBody, ChatItem, ItemBody};

use super::items::Entry;
use super::timers::Purpose;
use super::{Conversation, Effects, Request, Shown, TimerId, new_item};
use crate::typed_bytes;

/// How long streamed text waits to be merged with the pieces after it.
const FLUSH_MS: u64 = 100;

impl Conversation {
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
            let timer = self.timers.start(Purpose::Flush);
            self.out.requests.push(Request::StartTimer {
                timer,
                after_ms: FLUSH_MS,
            });
            return;
        }
        self.flush_text();
        let event = self.log.append(self.now, body);
        self.out.events.push(event);
    }

    /// Numbers the streamed text that waited, as one event.
    pub(super) fn flush_text(&mut self) {
        if let Some((at, id, text)) = self.unnumbered.take() {
            self.timers.cancel(Purpose::Flush);
            let event = self
                .log
                .append(at, ChatEventBody::TextAppended { id, text });
            self.out.events.push(event);
        }
    }

    pub(super) fn request(&mut self, request: Request) {
        if let Request::Type(text) = &request {
            debug_assert!(typed_bytes(text).is_ok(), "never typed: {text:?}");
        }
        self.out.requests.push(request);
    }

    pub(super) fn start_timer(&mut self, purpose: Purpose, after_ms: u64) {
        self.timers.cancel(purpose);
        let timer = self.timers.start(purpose);
        self.request(Request::StartTimer { timer, after_ms });
    }

    /// `{prefix}-{n}`, counting every id this conversation gives an item.
    pub(super) fn next_item_id(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}-{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// An id for a bridge request, of `^[0-9a-z-]{1,40}$`.
    pub(super) fn next_request_id(&mut self, kind: &str) -> String {
        let id = format!("{}{kind}-{}", self.request_prefix, self.next_request);
        self.next_request += 1;
        id
    }

    /// Adds an item after everything else; a streamed block still open ends first.
    pub(super) fn add_item(&mut self, entry: Entry) -> ChatItem {
        self.close_block();
        self.add_entry(entry, false)
    }

    pub(super) fn add_entry(&mut self, mut entry: Entry, is_first: bool) -> ChatItem {
        self.flush_text();
        entry.item.order = if is_first { 0 } else { self.log.next() };
        entry.item.at = self.now;
        let id = entry.item.id.clone();
        if is_first {
            self.items.push_front(entry);
        } else {
            self.items.push(entry);
        }
        let item = self
            .items
            .get(&id)
            .map(|entry| entry.item.clone())
            .unwrap_or_else(|| new_item(id, ItemBody::Unknown));
        self.note_card(&item);
        self.emit(ChatEventBody::ItemAdded { item: item.clone() });
        item
    }

    /// Changes an item and tells the viewers; nothing for an item memory no longer has.
    pub(super) fn change_item(
        &mut self,
        id: &str,
        change: impl FnOnce(&mut Entry),
    ) -> Option<ChatItem> {
        let item = self.items.change(id, change)?;
        self.note_card(&item);
        self.emit(ChatEventBody::ItemChanged { item: item.clone() });
        Some(item)
    }

    /// The desktop's state holds the waiting cards' inputs.
    pub(super) fn note_card(&mut self, item: &ChatItem) {
        if matches!(item.body, ItemBody::Card(_)) {
            self.desktop_revision += 1;
        }
    }

    /// The derived values the log has not said yet; memory's bounds kept after the input.
    pub(super) fn refresh(&mut self) {
        self.tasks.fit();
        if self.successor.is_some() {
            self.show_next_standing();
            return;
        }
        self.settle_limit();
        self.show(Shown {
            status: self.status(),
            controls: self.controls.view(),
            queue: self.queue_view(),
        });
    }

    /// The log says of `now` what it has not said yet.
    pub(super) fn show(&mut self, now: Shown) {
        let Shown {
            status,
            controls,
            queue,
        } = now;
        if status != self.shown.status {
            self.shown.status = status.clone();
            self.emit(ChatEventBody::StatusChanged { status });
        }
        if controls != self.shown.controls {
            self.shown.controls = controls.clone();
            self.emit(ChatEventBody::ControlsChanged { controls });
        }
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
        let queue = self.queue_view();
        if !queue.is_empty() {
            self.shown.queue = queue.clone();
            self.emit(ChatEventBody::QueueChanged { queue });
        }
    }

    /// The person's messages on their way, then what waits. One going into the box during a turn
    /// is on its way from the moment it was sent, not only from its Enter.
    pub(super) fn queue_view(&self) -> Vec<cm_chat_proto::QueuedMessage> {
        let mut queue = self.reach.view();
        if self.turn.is_running {
            let going = self.delivery.going().iter();
            let persons = going.filter(|entry| entry.is_person && entry.is_next_step);
            queue.extend(persons.map(super::queue::Entry::view));
        }
        queue.extend(self.queue.view());
        queue
    }

    pub(super) fn take_effects(&mut self) -> Effects {
        let out = std::mem::take(&mut self.out);
        Effects {
            events: out.events,
            requests: out.requests,
            reply: None,
            successor: None,
        }
    }

    pub(super) fn on_timer(&mut self, timer: TimerId) {
        match self.timers.fire(timer) {
            Some(Purpose::Flush) => self.flush_text(),
            Some(Purpose::Ready) => self.ready_timed_out(),
            Some(Purpose::Handover) => self.handover_timed_out(),
            Some(Purpose::Untold) => self.enter_untold(),
            Some(Purpose::Missing) => self.missing_due(),
            Some(Purpose::Delivery) => self.delivery_timed_out(),
            Some(Purpose::ModePress) => self.mode_press_timed_out(),
            Some(Purpose::FirstMode) => self.first_mode_timed_out(),
            Some(Purpose::ModelAnswer) => self.model_switch_timed_out(),
            Some(Purpose::EffortAnswer) => self.effort_switch_timed_out(),
            Some(Purpose::SwitchRest) => self.switch_rested(),
            Some(Purpose::PlanDeadline) => self.plan_deadline_passed(),
            Some(Purpose::PlanFooter) => self.plan_footer_waited(),
            Some(Purpose::UltracodeAnswer) => self.ultracode_timed_out(),
            Some(Purpose::UltracodeFollow) => self.end_ultracode_follow(),
            Some(Purpose::FastAnswer) => self.fast_timed_out(),
            Some(Purpose::StyleAnswer) => self.style_timed_out(),
            Some(Purpose::TaskStop(number)) => self.task_stop_timed_out(number),
            Some(Purpose::McpReconnect(number)) => self.mcp_reconnect_timed_out(number),
            Some(Purpose::Relaunch) => self.relaunch_timed_out(),
            Some(Purpose::MenuClose) => self.menu_closed(),
            Some(Purpose::NextStep) => self.retry_next_step(),
            Some(Purpose::Reach) => self.rung_due(),
            Some(Purpose::Settle) => self.settle_due(),
            Some(Purpose::Compaction) => self.compaction_told_over(),
            None => {}
        }
    }
}
