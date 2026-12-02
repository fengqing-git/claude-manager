//! Typing a message into the terminal's box, as a person enters it (`composerSend.ts`): images
//! saved in Linux and their paths pasted until the CLI shows them attached, words filled in by
//! the plugin or else pasted, then Enter. From the Enter the CLI has 20 s to start a turn.

use std::collections::VecDeque;

use cm_chat_proto::{ChatImage, Timestamp, notice};

use super::menu::Holder;
use super::queue::{self, Batch};
use super::timers::Purpose;
use super::turn::millis_between;
use super::typing::{as_prompt, has_mention, pasted, sanitize};
use super::{Conversation, Request};
use crate::wire::{BridgeCommand, FillMode, FillRefusal};

const ATTACH_WAIT_MS: u64 = 4000;
const FILL_WAIT_MS: u64 = 5000;
const ENTER_WAIT_MS: u64 = 100;
const HANDOVER_WAIT_MS: u64 = 20_000;
/// The CLI may not have seen the last Enter yet: the box then holds what went in before.
const ENTER_SEEN_MS: u64 = 2_000;
/// Such a message goes again after this.
const ENTER_SEEN_RETRY_MS: u64 = 300;
/// How long after the box would not take a message for the next step it goes again.
const NEXT_STEP_RETRY_MS: u64 = 5_000;
/// Each time after waits twice as long, this often.
const NEXT_STEP_DOUBLINGS: u8 = 3;
const ENTER: &str = "\r";

/// A message on its way in.
#[derive(Debug, Clone)]
pub(super) struct Outgoing {
    /// Trimmed.
    pub(super) text: String,
    pub(super) images: Vec<ChatImage>,
    /// The queue's entries it was made of, which go back there when it does not go in.
    pub(super) entries: Vec<queue::Entry>,
}

impl Outgoing {
    fn is_command(&self) -> bool {
        self.text.starts_with('/')
    }
}

impl From<Batch> for Outgoing {
    fn from(batch: Batch) -> Self {
        Self {
            text: batch.text,
            images: batch.images,
            entries: batch.entries,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stage {
    /// The `/model` dialog this conversation opened must close first.
    AfterModelRead,
    Saving(usize),
    Attaching(usize),
    Filling(String),
    Entering,
}

#[derive(Debug, Default)]
pub(super) struct Delivery {
    current: Option<(Outgoing, Stage)>,
    /// Slash commands sent while another message was going in.
    commands: VecDeque<Outgoing>,
    /// Images typed in whose message the CLI has not reported yet.
    pub(super) sent_images: VecDeque<ChatImage>,
    /// The `[Image #N]` markers the terminal last showed.
    markers: u32,
    entered_at: Option<Timestamp>,
}

impl Delivery {
    pub(super) fn is_going(&self) -> bool {
        self.current.is_some()
    }

    /// The queue's entries of the message going in, until its Enter.
    pub(super) fn going(&self) -> &[queue::Entry] {
        self.current
            .as_ref()
            .map_or(&[], |(outgoing, _)| outgoing.entries.as_slice())
    }

    /// Images are being saved or attached: the box's markers say when one is in.
    pub(super) fn is_attaching(&self) -> bool {
        matches!(
            &self.current,
            Some((_, Stage::Saving(_) | Stage::Attaching(_)))
        )
    }

    /// What it holds that is not counted elsewhere: the message going in and those waiting.
    pub(super) fn bytes(&self) -> usize {
        let outgoing = |outgoing: &Outgoing| {
            outgoing.text.len()
                + super::queue::images_bytes(&outgoing.images)
                + outgoing
                    .entries
                    .iter()
                    .map(super::queue::Entry::bytes)
                    .sum::<usize>()
        };
        self.current
            .as_ref()
            .map_or(0, |(current, _)| outgoing(current))
            + self.commands.iter().map(outgoing).sum::<usize>()
            + super::queue::images_bytes(&self.sent_images)
    }
}

impl Conversation {
    /// The images of the message going in: they left the queue and may not be in Linux yet.
    pub fn images_going(&self) -> impl Iterator<Item = &str> {
        self.delivery
            .current
            .iter()
            .map(|(outgoing, _)| outgoing)
            .chain(&self.delivery.commands)
            .flat_map(|outgoing| &outgoing.images)
            .map(|image| image.id.as_str())
    }

    pub(super) fn start_delivery(&mut self, outgoing: Outgoing) {
        self.delivery.current = Some((outgoing, Stage::AfterModelRead));
        if !self.model_read.is_reading() {
            self.begin_typing();
        }
    }

    /// The `/model` dialog closed: what waited for it goes in.
    pub(super) fn after_model_read(&mut self) {
        if matches!(&self.delivery.current, Some((_, Stage::AfterModelRead))) {
            self.begin_typing();
        }
        self.pump();
    }

    fn stage(&mut self, stage: Stage) {
        if let Some((_, current)) = &mut self.delivery.current {
            *current = stage;
        }
    }

    fn outgoing(&self) -> Option<&Outgoing> {
        self.delivery.current.as_ref().map(|(outgoing, _)| outgoing)
    }

    fn begin_typing(&mut self) {
        match self.outgoing() {
            Some(outgoing) if !outgoing.images.is_empty() => {
                // Markers read before belong to another message: the screen says them anew.
                self.delivery.markers = 0;
                self.save_image(0);
            }
            Some(_) => self.enter_words(),
            None => {}
        }
    }

    fn save_image(&mut self, index: usize) {
        let Some(image) = self
            .outgoing()
            .and_then(|outgoing| outgoing.images.get(index))
        else {
            return;
        };
        let image = image.id.clone();
        self.stage(Stage::Saving(index));
        self.request(Request::SaveImage { image });
    }

    pub(super) fn on_image_saved(&mut self, id: &str, path: &str) {
        let Some((outgoing, Stage::Saving(index))) = &self.delivery.current else {
            return;
        };
        let index = *index;
        if outgoing
            .images
            .get(index)
            .is_none_or(|image| image.id != id)
        {
            return;
        }
        self.request(Request::Type(pasted(path)));
        self.stage(Stage::Attaching(index));
        if self.delivery.markers as usize > index {
            self.attached(index);
        } else {
            self.start_timer(Purpose::Delivery, ATTACH_WAIT_MS);
        }
    }

    pub(super) fn on_image_failed(&mut self, id: &str) {
        let is_ours = matches!(
            &self.delivery.current,
            Some((outgoing, Stage::Saving(index)))
                if outgoing.images.get(*index).is_some_and(|image| image.id == id)
        );
        if is_ours {
            self.fail_delivery(notice::IMAGE_FAILED, "");
        }
    }

    pub(super) fn on_image_markers(&mut self, count: u32) {
        self.delivery.markers = count;
        if let Some((_, Stage::Attaching(index))) = &self.delivery.current
            && count as usize > *index
        {
            let index = *index;
            self.attached(index);
        }
    }

    fn attached(&mut self, index: usize) {
        self.timers.cancel(Purpose::Delivery);
        let count = self.outgoing().map_or(0, |outgoing| outgoing.images.len());
        if index + 1 < count {
            self.save_image(index + 1);
        } else {
            self.enter_words();
        }
    }

    /// The words into the box: replacing it when they go alone, after the images when not. A
    /// trailing space keeps the CLI's own `@` menu from taking the Enter.
    fn enter_words(&mut self) {
        let Some(outgoing) = self.outgoing() else {
            return;
        };
        if outgoing.is_command() && outgoing.images.is_empty() {
            let typed = pasted(&outgoing.text);
            self.request(Request::Type(typed));
            self.entering();
            return;
        }
        if outgoing.text.is_empty() {
            self.entering();
            return;
        }
        let words = sanitize(&outgoing.text);
        let (text, mode) = if outgoing.images.is_empty() {
            (format!("{} ", as_prompt(&words)), FillMode::Replace)
        } else {
            (format!(" {words} "), FillMode::Append)
        };
        let request_id = self.next_request_id("p");
        self.stage(Stage::Filling(request_id.clone()));
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id,
            text,
            mode,
            over: None,
        }));
        self.start_timer(Purpose::Delivery, FILL_WAIT_MS);
    }

    pub(super) fn on_prompt_filled(
        &mut self,
        request_id: &str,
        is_filled: bool,
        refusal: Option<FillRefusal>,
    ) {
        if self.box_looked_at(request_id, is_filled, refusal) {
            return;
        }
        if !matches!(&self.delivery.current, Some((_, Stage::Filling(id))) if id == request_id) {
            return;
        }
        self.timers.cancel(Purpose::Delivery);
        match refusal.filter(|_| !is_filled) {
            None if is_filled => {
                self.menu_gone();
                self.entering();
            }
            Some(FillRefusal::Dialog) => {
                let holder = self.holder();
                let turned_away = self.delivery.going().first().map(|entry| entry.id.clone());
                self.fail_delivery(notice::SUBMIT_BLOCKED, "dialog");
                if holder == Holder::Menu {
                    self.note_menu(turned_away);
                }
            }
            Some(FillRefusal::Draft) => {
                if !self.enter_is_on_its_way() {
                    self.fail_delivery(notice::SUBMIT_BLOCKED, "draft");
                }
            }
            _ => self.paste_words(),
        }
    }

    /// What the box holds may be the message before this one, whose Enter comes another way: a
    /// message for the next step goes again in a moment, and nobody hears of it.
    fn enter_is_on_its_way(&mut self) -> bool {
        let is_recent = self
            .delivery
            .entered_at
            .is_some_and(|at| millis_between(at, self.now) < ENTER_SEEN_MS);
        let is_next_step = self
            .delivery
            .going()
            .first()
            .is_some_and(|entry| entry.is_next_step);
        if !is_recent || !is_next_step || !self.turn.is_running {
            return false;
        }
        if let Some(outgoing) = self.take_outgoing() {
            self.queue.hold_head(outgoing.entries);
            self.start_timer(Purpose::NextStep, ENTER_SEEN_RETRY_MS);
        }
        true
    }

    /// The plugin could not fill the box: the words are pasted, as the person would.
    fn paste_words(&mut self) {
        let Some(outgoing) = self.outgoing() else {
            return;
        };
        let words = sanitize(&outgoing.text);
        let tail = if has_mention(&outgoing.text) { " " } else { "" };
        let typed = if outgoing.images.is_empty() {
            format!("{}{tail}", as_prompt(&words))
        } else {
            format!(" {words}{tail}")
        };
        self.request(Request::Type(pasted(&typed)));
        self.entering();
    }

    /// The box holds it already: Enter alone.
    pub(super) fn enter_as_it_stands(&mut self, outgoing: Outgoing) {
        self.delivery.current = Some((outgoing, Stage::Entering));
        self.start_timer(Purpose::Delivery, ENTER_WAIT_MS);
    }

    /// Takes back what is going in, before its Enter.
    pub(super) fn take_outgoing(&mut self) -> Option<Outgoing> {
        self.timers.cancel(Purpose::Delivery);
        self.delivery.current.take().map(|(outgoing, _)| outgoing)
    }

    fn entering(&mut self) {
        let images = self
            .outgoing()
            .map(|outgoing| outgoing.images.clone())
            .unwrap_or_default();
        self.delivery.sent_images.extend(images);
        self.stage(Stage::Entering);
        self.start_timer(Purpose::Delivery, ENTER_WAIT_MS);
    }

    pub(super) fn delivery_timed_out(&mut self) {
        match self
            .delivery
            .current
            .as_ref()
            .map(|(_, stage)| stage.clone())
        {
            Some(Stage::Attaching(_)) => self.fail_delivery(notice::IMAGE_FAILED, ""),
            Some(Stage::Filling(_)) => self.paste_words(),
            Some(Stage::Entering) => self.press_enter(),
            _ => {}
        }
    }

    fn press_enter(&mut self) {
        let Some((outgoing, _)) = self.delivery.current.take() else {
            return;
        };
        // Busy before the Enter: the turn it starts may be heard of at once.
        // What goes in during a turn starts none of its own: the CLI reads it at its next step,
        // or begins a turn with it once this one ends.
        let is_next_step = outgoing.entries.iter().any(|entry| entry.is_next_step);
        let is_during_turn = is_next_step && self.turn.is_running;
        if !is_during_turn && (!outgoing.images.is_empty() || !outgoing.is_command()) {
            self.note_handover();
        }
        self.entered();
        self.delivery.entered_at = Some(self.now);
        self.request(Request::Type(ENTER.to_owned()));
        if self.is_followed(&outgoing.entries) {
            self.note_handed(outgoing.entries, outgoing.text);
        }
        self.pump();
    }

    /// The box would not take it: the queue gets it back first, failed, and stops there.
    fn fail_delivery(&mut self, code: &str, detail: &str) {
        self.timers.cancel(Purpose::Delivery);
        let Some((outgoing, _)) = self.delivery.current.take() else {
            return;
        };
        self.put_back_failed(outgoing.entries, code, detail);
    }

    pub(super) fn put_back_failed(&mut self, entries: Vec<queue::Entry>, code: &str, detail: &str) {
        match entries.first() {
            // It goes again by itself: said once, then ever more seldom.
            Some(entry) if entry.is_next_step => {
                let refusals = entry.refusals;
                // It reached no turn, said or not.
                self.turn.is_awaiting = false;
                self.turn.is_queued_handover = false;
                if refusals == 0 {
                    self.add_notice(code, detail);
                }
                let wait = NEXT_STEP_RETRY_MS << refusals.min(NEXT_STEP_DOUBLINGS);
                self.start_timer(Purpose::NextStep, wait);
            }
            _ => self.add_notice(code, detail),
        }
        if !entries.is_empty() {
            self.queue.put_back(entries, true);
        }
        self.pump();
    }

    /// The conversation ended: what was going in goes back to the queue, as it was.
    pub(super) fn abandon_delivery(&mut self) {
        if let Some((outgoing, _)) = self.delivery.current.take() {
            self.queue.put_back(outgoing.entries, false);
        }
        self.delivery.commands.clear();
    }

    pub(super) fn queue_command(&mut self, outgoing: Outgoing) {
        if self.delivery.is_going() {
            self.delivery.commands.push_back(outgoing);
        } else {
            self.start_delivery(outgoing);
        }
    }

    pub(super) fn note_handover(&mut self) {
        self.turn.is_awaiting = true;
        self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
    }

    pub(super) fn handover_timed_out(&mut self) {
        if self.turn.is_awaiting {
            self.turn.is_awaiting = false;
            self.turn.is_queued_handover = false;
            self.pump();
        }
    }

    /// A hand-over is over once its turn starts or cannot.
    pub(super) fn follow_handover(&mut self) {
        if !self.turn.is_awaiting {
            self.timers.cancel(Purpose::Handover);
        }
    }

    /// Hands over what goes next, once nothing else is going in and the CLI is free.
    pub(super) fn pump(&mut self) {
        if !self.is_active() || self.delivery.is_going() || self.reach.is_looking() {
            return;
        }
        if let Some(command) = self.delivery.commands.pop_front() {
            self.start_delivery(command);
            return;
        }
        let is_during_turn = self.takes_next_step();
        let is_waiting = self.queue.is_head_failed() || self.queue.is_head_held();
        if (self.is_busy() && !is_during_turn) || is_waiting {
            return;
        }
        let Some(batch) = self.queue.take_batch() else {
            return;
        };
        // Busy while it goes in, so nothing is sent past it; its row says that it waited.
        if !is_during_turn {
            self.turn.is_awaiting = true;
            self.turn.is_queued_handover = true;
        }
        self.start_delivery(Outgoing::from(batch));
    }

    /// A turn runs, nothing but the turn holds the box, and what goes next is for its next step.
    pub(super) fn takes_next_step(&self) -> bool {
        self.turn.is_running
            && !self.turn.is_awaiting
            && self.queue.is_head_next_step()
            && !self.queue.is_head_held()
            && self.holder() == Holder::Turn
            && !self.reach.is_stopping()
    }

    /// The box would not take a message for the next step a while ago: it goes again.
    pub(super) fn retry_next_step(&mut self) {
        if self.queue.is_head_failed() && self.queue.is_head_next_step() {
            self.queue.retry_head();
            self.pump();
        }
    }

    /// Sends what waits without waiting for the turn: a running turn is stopped, and its end
    /// hands the queue over. With no turn running the head goes now, also after it failed.
    pub(super) fn send_now(&mut self) {
        if !self.is_active() {
            return;
        }
        if self.turn.is_running {
            if !self.interrupts_now() {
                self.request(Request::Bridge(BridgeCommand::Abort { note: None }));
            }
            return;
        }
        if self.turn.is_awaiting {
            return;
        }
        self.queue.retry_head();
        self.pump();
    }
}
