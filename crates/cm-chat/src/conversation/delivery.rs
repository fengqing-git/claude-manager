//! Typing a message into the terminal's box, as a person enters it (`composerSend.ts`): images
//! saved in Linux and their paths pasted until the CLI shows them attached, words filled in by
//! the plugin or else pasted, then Enter. From the Enter the CLI has 20 s to start a turn.
//!
//! Until Claude Code's record holds it, it comes back should `claude` end ([`super::unrecorded`]).
//!
//! Pictures of a message that does not go in are cleared from the box, and once more before the
//! next one, so that none goes along with it.

use std::collections::{HashSet, VecDeque};

use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{ChatImage, ItemBody, Timestamp, notice};

use super::menu::Holder;
use super::queue::{self, Batch};
use super::timers::Purpose;
use super::turn::millis_between;
use super::typing::{as_prompt, has_mention, is_command, is_exit, pasted, sanitize};
use super::unrecorded::Unrecorded;
use super::{Conversation, PersonMessages, Request};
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
    /// With pictures ahead of it the CLI reads it as words.
    fn is_command(&self) -> bool {
        self.images.is_empty() && is_command(&self.text)
    }

    /// It ends the CLI, and starts no turn.
    fn is_exit(&self) -> bool {
        self.images.is_empty() && is_exit(&self.text)
    }
}

impl From<queue::Entry> for Outgoing {
    fn from(entry: queue::Entry) -> Self {
        Self {
            text: entry.text.clone(),
            images: entry.images.clone(),
            entries: vec![entry],
        }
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
    /// Nothing of it is in the box yet.
    Starting,
    /// The box is emptied of what an earlier message left there.
    Clearing {
        request_id: String,
        /// Tried next when the box holds more than pictures.
        path: Option<String>,
    },
    Saving(usize),
    Attaching {
        index: usize,
        path: String,
    },
    Filling(String),
    Entering,
}

/// What the box may still hold: pictures of a message that did not go in, or a stopped command.
#[derive(Debug, Clone)]
struct Leftover {
    /// The words that may stand there: the path pasted last, if the CLI may not have taken it, or
    /// that command.
    words: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct Delivery {
    current: Option<(Outgoing, Stage)>,
    /// Where the log stood at the Enter of a command with something of the person's behind it,
    /// until the CLI told of it.
    awaited_command: Option<u64>,
    /// The command the last Enter was for.
    entered_command: Option<String>,
    /// Images typed in whose message the CLI has not reported yet.
    pub(super) sent_images: VecDeque<ChatImage>,
    leftover: Option<Leftover>,
    /// The queue's entry that goes again by itself, once the CLI has seen the Enter before it.
    going_again: Option<String>,
    entered_at: Option<Timestamp>,
    pub(super) unrecorded: Unrecorded,
    /// Stopped between its Enter and its turn, which the CLI cannot stop before it starts.
    is_stop_wanted: bool,
    /// The fill of a message stopped before the plugin's answer, and its words.
    stopped_fill: Option<(String, String)>,
}

impl Delivery {
    pub(super) fn is_going(&self) -> bool {
        self.current.is_some()
    }

    /// The queue's entry that goes again by itself in a moment.
    pub(super) fn going_again(&self) -> Option<&str> {
        self.going_again.as_deref()
    }

    /// The queue's entries of the message going in, until its Enter.
    pub(super) fn going(&self) -> &[queue::Entry] {
        self.current
            .as_ref()
            .map_or(&[], |(outgoing, _)| outgoing.entries.as_slice())
    }

    /// A picture's path went into the box: its markers say when it is in. Only those read from
    /// then on count: what the box showed before may be the message before this one.
    pub(super) fn is_attaching(&self) -> bool {
        matches!(&self.current, Some((_, Stage::Attaching { .. })))
    }

    /// A new `claude` starts with an empty box.
    pub(super) fn forget_box(&mut self) {
        self.leftover = None;
    }

    /// The box may hold pictures no longer known here, as after a restart: clear it first.
    pub(super) fn expect_leftover(&mut self) {
        self.leftover.get_or_insert(Leftover { words: None });
    }

    /// The CLI gives a command stopped with Esc back to its box, with all that came after its
    /// name.
    pub(super) fn expect_command_back(&mut self, name: &str) {
        let entered = self.entered_command.as_deref();
        let words = entered.filter(|words| words.split_whitespace().next() == Some(name));
        self.leftover = Some(Leftover {
            words: Some(words.unwrap_or(name).to_owned()),
        });
    }

    /// What the message going in has put into the box that is not to stay there.
    fn left_in_box(&self) -> Option<Leftover> {
        let (outgoing, stage) = self.current.as_ref()?;
        match stage {
            Stage::Saving(index) if *index > 0 => Some(Leftover { words: None }),
            Stage::Attaching { path, .. } => Some(Leftover {
                words: Some(path.clone()),
            }),
            Stage::Filling(_) | Stage::Entering if !outgoing.images.is_empty() => {
                Some(Leftover { words: None })
            }
            _ => None,
        }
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
            + super::queue::images_bytes(&self.sent_images)
            + self.unrecorded.bytes()
            + self.entered_command.as_ref().map_or(0, String::len)
    }
}

impl Conversation {
    /// The images of every message that waits, goes in or may come back: they are still needed.
    pub fn images_held(&self) -> HashSet<&str> {
        if let Some(successor) = &self.successor {
            return successor.images_held();
        }
        let entered = self.delivery.unrecorded.entries();
        entered
            .chain(self.reach.entries())
            .chain(self.delivery.going())
            .chain(self.queue.entries())
            .flat_map(|entry| &entry.images)
            .map(|image| image.id.as_str())
            .collect()
    }

    pub(super) fn start_delivery(&mut self, outgoing: Outgoing) {
        self.delivery.current = Some((outgoing, Stage::Starting));
        self.begin_typing();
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
        match &self.delivery.leftover {
            Some(leftover) => {
                let words = leftover.words.clone();
                self.clear_before_typing(" ", words);
            }
            None => self.type_message(),
        }
    }

    fn type_message(&mut self) {
        match self.outgoing() {
            Some(outgoing) if !outgoing.images.is_empty() => self.save_image(0),
            Some(_) => self.enter_words(),
            None => {}
        }
    }

    /// The plugin empties the box only when it holds nothing but pictures and `words`.
    pub(super) fn clear_box(&mut self, words: &str) -> String {
        let request_id = self.next_request_id("p");
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id: request_id.clone(),
            text: " ".to_owned(),
            mode: FillMode::Replace,
            over: Some(words.to_owned()),
        }));
        request_id
    }

    fn clear_before_typing(&mut self, words: &str, path: Option<String>) {
        let request_id = self.clear_box(words);
        self.stage(Stage::Clearing { request_id, path });
        self.start_timer(Purpose::Delivery, FILL_WAIT_MS);
    }

    fn box_cleared(&mut self, is_filled: bool, refusal: Option<FillRefusal>, path: Option<String>) {
        self.timers.cancel(Purpose::Delivery);
        match refusal.filter(|_| !is_filled) {
            Some(FillRefusal::Draft) => match path {
                // A picture the CLI could not read stays as its path.
                Some(path) => self.clear_before_typing(&path, None),
                None => self.turned_away_by_draft(),
            },
            Some(FillRefusal::Dialog) => self.turned_away_by_dialog(),
            refusal => {
                // Emptied now or before; what could not be asked about is tried again next time.
                if is_filled || refusal == Some(FillRefusal::Absent) {
                    self.delivery.leftover = None;
                }
                self.type_message();
            }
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
        self.stage(Stage::Attaching {
            index,
            path: path.to_owned(),
        });
        self.start_timer(Purpose::Delivery, ATTACH_WAIT_MS);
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
        if let Some((_, Stage::Attaching { index, .. })) = &self.delivery.current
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
    /// trailing space keeps the CLI's own menus from taking the Enter. A command goes in the same
    /// way: typed past the plugin it is lost in a dialog, or sent as the end of a draft.
    fn enter_words(&mut self) {
        let Some(outgoing) = self.outgoing() else {
            return;
        };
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
        match &self.delivery.current {
            Some((
                _,
                Stage::Clearing {
                    request_id: id,
                    path,
                },
            )) if id == request_id => {
                let path = path.clone();
                self.box_cleared(is_filled, refusal, path);
                return;
            }
            Some((_, Stage::Filling(id))) if id == request_id => {}
            _ => {
                self.clear_stopped_fill(request_id, is_filled);
                return;
            }
        }
        self.timers.cancel(Purpose::Delivery);
        match refusal.filter(|_| !is_filled) {
            None if is_filled => {
                self.menu_gone();
                self.entering();
            }
            Some(FillRefusal::Dialog) => self.turned_away_by_dialog(),
            Some(FillRefusal::Draft) => self.turned_away_by_draft(),
            _ => self.paste_words(),
        }
    }

    /// A dialog or a menu of the CLI's own holds the keys.
    fn turned_away_by_dialog(&mut self) {
        let holder = self.holder();
        let turned_away = self.delivery.going().first().map(|entry| entry.id.clone());
        self.fail_delivery(notice::SUBMIT_BLOCKED, "dialog");
        if holder == Holder::Menu {
            self.note_menu(turned_away);
        }
    }

    fn turned_away_by_draft(&mut self) {
        if !self.enter_is_on_its_way() {
            self.fail_delivery(notice::SUBMIT_BLOCKED, "draft");
        }
    }

    /// What the box holds may be the message before this one, whose Enter comes another way: a
    /// message for the next step, a command or what follows one goes again in a moment, and
    /// nobody hears of it.
    fn enter_is_on_its_way(&mut self) -> bool {
        // The clock may have been set back since: it then tells nothing.
        let is_recent = self
            .delivery
            .entered_at
            .is_some_and(|at| at <= self.now && millis_between(at, self.now) < ENTER_SEEN_MS);
        let goes_again = self.delivery.going().first().is_some_and(|entry| {
            entry.is_command()
                || self.delivery.entered_command.is_some()
                || (entry.is_next_step && self.turn.is_running)
        });
        if !is_recent || !goes_again {
            return false;
        }
        if let Some(outgoing) = self.take_outgoing() {
            if !outgoing.is_command() {
                self.turn.is_awaiting = false;
                self.turn.is_queued_handover = false;
            }
            self.delivery.going_again = outgoing.entries.first().map(|entry| entry.id.clone());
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
        if outgoing.is_command() && self.terminal_need().is_some() {
            self.turned_away_by_dialog();
            return;
        }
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
        if let Some(leftover) = self.delivery.left_in_box() {
            self.delivery.leftover = Some(leftover);
        }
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
            // A plugin that does not answer cannot clear the box: it is typed into as it is.
            Some(Stage::Clearing { .. }) => self.type_message(),
            Some(Stage::Attaching { .. }) => self.fail_delivery(notice::IMAGE_FAILED, ""),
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
        let is_command = outgoing.is_command();
        if !is_during_turn && !is_command {
            self.note_handover();
            // A crew's go again by themselves ([`super::reach`]).
            if self.person == PersonMessages::AfterTurn && !outgoing.is_exit() {
                let entries = outgoing.entries.clone();
                self.delivery.unrecorded.entered(entries, &outgoing.text);
            }
        }
        self.entered();
        self.delivery.entered_command = is_command.then(|| outgoing.text.clone());
        self.delivery.entered_at = Some(self.now);
        self.request(Request::Type(ENTER.to_owned()));
        if !is_command && self.is_followed(&outgoing.entries) {
            self.note_handed(outgoing.entries, outgoing.text);
        }
        if is_command && !self.turn.is_running && self.queue.has_persons_entry() {
            // It may start a turn, or another conversation: what waits is not to go in before.
            self.delivery.awaited_command = Some(self.log.next());
            self.start_timer(Purpose::NextStep, ENTER_SEEN_MS);
        }
        self.pump();
    }

    /// What waits behind a command goes once the CLI told of it, or after the turn it started.
    fn follow_command(&mut self) {
        let Some(place) = self.delivery.awaited_command else {
            return;
        };
        let is_told = self
            .items
            .iter()
            .rev()
            .take_while(|entry| entry.item.order >= place)
            .any(|entry| matches!(entry.item.body, ItemBody::Command { .. }));
        if is_told || self.turn.is_running {
            self.delivery.awaited_command = None;
            self.pump();
        }
    }

    /// Takes back what is going in, its pictures out of the box too.
    fn take_back(&mut self) -> Option<Outgoing> {
        let left = self.delivery.left_in_box();
        let outgoing = self.take_outgoing()?;
        if let Some(Leftover { words }) = left {
            self.clear_box(" ");
            if let Some(words) = words {
                self.clear_box(&words);
            }
        }
        Some(outgoing)
    }

    /// The box would not take it: the queue gets it back first, failed, and stops there.
    fn fail_delivery(&mut self, code: &str, detail: &str) {
        if let Some(outgoing) = self.take_back() {
            self.put_back_failed(outgoing.entries, code, detail);
        }
    }

    /// A stop with no turn under way. What is going in comes back first in the queue, not sent;
    /// what was entered has its turn stopped as that starts. Whatever waits goes no further by
    /// itself. A crew's conversations have rules of their own ([`super::reach`]).
    pub(super) fn stop_before_turn(&mut self) {
        if self.person != PersonMessages::AfterTurn {
            return;
        }
        let Some((going, stage)) = &self.delivery.current else {
            self.delivery.is_stop_wanted = self.turn.is_awaiting;
            if self.turn.is_awaiting {
                self.queue.hold();
            }
            return;
        };
        let words = sanitize(&going.text);
        if going.is_command() {
            // What is awaited is the message entered before it.
            self.delivery.is_stop_wanted = self.turn.is_awaiting;
        } else {
            self.turn.is_awaiting = false;
            self.turn.is_queued_handover = false;
        }
        match stage.clone() {
            Stage::Filling(request_id) => self.delivery.stopped_fill = Some((request_id, words)),
            Stage::Entering => {
                let sent = &mut self.delivery.sent_images;
                let kept = sent.len().saturating_sub(going.images.len());
                sent.truncate(kept);
                if !words.is_empty() {
                    self.clear_box(&words);
                }
            }
            _ => {}
        }
        if let Some(outgoing) = self.take_back() {
            self.queue.hold_head(outgoing.entries);
        }
    }

    /// The words of a message stopped meanwhile are in the box after all: out again.
    fn clear_stopped_fill(&mut self, request_id: &str, is_filled: bool) {
        let stopped = self
            .delivery
            .stopped_fill
            .take_if(|fill| fill.0 == request_id);
        if let Some((_, words)) = stopped.filter(|_| is_filled) {
            self.clear_box(&words);
        }
    }

    /// The turn of what was stopped before it began has started, or none will.
    fn stop_as_it_starts(&mut self) {
        if self.turn.is_awaiting || !std::mem::take(&mut self.delivery.is_stop_wanted) {
            return;
        }
        if self.turn.is_running {
            self.request(Request::Bridge(BridgeCommand::Abort { note: None }));
        }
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

    /// The conversation ended: what was going in goes back to the queue, as it was. Ahead of it
    /// what was entered and is on no record, for the person to send.
    pub(super) fn abandon_delivery(&mut self) {
        if let Some((outgoing, _)) = self.delivery.current.take() {
            self.queue.put_back(outgoing.entries, false);
        }
        let entered = self.delivery.unrecorded.take_entries();
        self.queue.put_back(entered, true);
    }

    pub(super) fn note_handover(&mut self) {
        self.turn.is_awaiting = true;
        self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
    }

    /// Nothing came of the Enter. Its words may still stand in the terminal's box, or be gone:
    /// the person looks, since sent again by itself it could go twice.
    pub(super) fn handover_timed_out(&mut self) {
        let is_followed = self.turn.is_awaiting || self.delivery.unrecorded.is_awaited();
        if is_followed && self.reach.compacting_since().is_some() {
            // Nothing is read before that is over.
            self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
            return;
        }
        if self.turn.is_running {
            // Nor, but at its next step, before a turn is that began ahead of it.
            return;
        }
        self.delivery.is_stop_wanted = false;
        for message in self.delivery.unrecorded.give_up() {
            // Nobody saw it arrive: a window that lost its answer may send it again.
            for key in &message.keys {
                self.keys.unstarted(key, true);
            }
            self.add_notice(notice::TURN_NOT_STARTED, queue_preview(&message.text));
        }
        if self.turn.is_awaiting {
            self.turn.is_awaiting = false;
            self.turn.is_queued_handover = false;
            self.pump();
        }
    }

    /// A turn ended: what was entered as it ran is read from now on, and has its time anew.
    pub(super) fn wait_for_entered(&mut self) {
        if self.delivery.unrecorded.is_awaited() {
            self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
        }
    }

    /// A hand-over is over once its turn starts or cannot, and the record holds its words.
    pub(super) fn follow_handover(&mut self) {
        self.stop_as_it_starts();
        if !self.turn.is_awaiting && !self.delivery.unrecorded.is_awaited() {
            self.timers.cancel(Purpose::Handover);
        }
        self.follow_command();
    }

    /// Hands over what goes next, once nothing else is going in and the CLI is free.
    pub(super) fn pump(&mut self) {
        if !self.is_active() || self.delivery.is_going() || self.reach.is_looking() {
            return;
        }
        let is_during_turn = self.is_for_next_step();
        if (self.is_busy() && !is_during_turn) || self.is_head_waiting() || self.is_switch_first() {
            return;
        }
        let Some(batch) = self.queue.take_batch() else {
            return;
        };
        let outgoing = Outgoing::from(batch);
        // Busy while it goes in, so nothing is sent past it; its row says that it waited. A
        // command may start no turn.
        if !is_during_turn && !outgoing.is_command() {
            self.turn.is_awaiting = true;
            self.turn.is_queued_handover = true;
        }
        self.start_delivery(outgoing);
    }

    /// What goes next waits for the person, for the command before it or, a command itself, for
    /// what the terminal asks.
    fn is_head_waiting(&self) -> bool {
        self.queue.is_head_failed()
            || self.queue.is_head_held()
            || self.delivery.awaited_command.is_some()
            || (self.is_head_command() && self.terminal_need().is_some())
    }

    pub(super) fn is_head_command(&self) -> bool {
        let head = self.queue.entries().first();
        head.is_some_and(queue::Entry::is_command)
    }

    /// What goes next may go with nothing that hands it over: into the turn that runs, or a
    /// command, once the terminal asks nothing.
    pub(super) fn takes_next_step(&self) -> bool {
        self.is_for_next_step() || self.is_head_command()
    }

    /// A turn runs, nothing but the turn holds the box, and what goes next is for its next step.
    fn is_for_next_step(&self) -> bool {
        self.turn.is_running
            && !self.turn.is_awaiting
            && self.queue.is_head_next_step()
            && !self.queue.is_head_held()
            && self.holder() == Holder::Turn
            && !self.reach.is_stopping()
    }

    /// The box would not take a message for the next step, or one right behind an Enter, a while
    /// ago: it goes again. Any other waits for the person.
    pub(super) fn retry_next_step(&mut self) {
        if self.delivery.awaited_command.take().is_some() {
            self.pump();
        }
        let going_again = self.delivery.going_again.take();
        let goes_again = self.queue.entries().first().is_some_and(|head| {
            head.is_failed && (head.is_next_step || going_again.as_ref() == Some(&head.id))
        });
        if goes_again {
            self.queue.retry_head();
            self.pump();
        }
    }

    /// Sends what waits without waiting for the turn: a running turn, or a compaction, is stopped,
    /// and its end hands the queue over. With neither the head goes now. Either way also after it
    /// failed or was kept.
    pub(super) fn send_now(&mut self) {
        if !self.is_active() {
            // It goes once `claude` is ready.
            self.queue.release();
            return;
        }
        if self.turn.is_running || self.is_compacting_alone() {
            if !self.queue.is_head_next_step() {
                self.queue.release();
            }
            if !self.stop_compaction() && !self.interrupts_now() {
                self.request(Request::Bridge(BridgeCommand::Abort { note: None }));
            }
            return;
        }
        if self.turn.is_awaiting {
            return;
        }
        self.queue.release();
        self.pump();
    }
}
