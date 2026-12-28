//! Typing a message into the terminal's box, as a person enters it (`composerSend.ts`): images
//! saved in Linux and their paths pasted until the CLI shows them attached, words filled in by
//! the plugin or else pasted ([`fill`]), then Enter. From the Enter the CLI has 20 s to start a
//! turn, and an Enter that did nothing is pressed again ([`handover`]).
//!
//! Until Claude Code's record holds it, it comes back should `claude` end ([`super::unrecorded`]).
//! In a crew's conversation it goes in anew should its words get lost on the way ([`missing`]).
//!
//! Pictures of a message that does not go in are cleared from the box, and once more before the
//! next one, so that none goes along with it, as are words that may stand there yet. Pictures are
//! pasted, whatever the box holds: the plugin looks at it before the first.

mod fill;
mod handover;
mod late;
mod missing;

use std::collections::{HashSet, VecDeque};

use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{ChatImage, ItemBody, Timestamp, notice};

pub(super) use self::fill::{FILL_WAIT_MS, MAX_ASKED};
pub(super) use self::missing::Gone;

use self::fill::Tried;
use self::handover::Untold;
use self::late::{Late, Own, Refused};
use self::missing::Missing;
use super::menu::Holder;
use super::queue::{self, Batch};
use super::reach::{ahead_of, holds};
use super::timers::Purpose;
use super::turn::millis_between;
use super::typing::{is_command, is_exit, pasted, sanitize};
use super::unrecorded::Unrecorded;
use super::{Conversation, PersonMessages, Request};
use crate::wire::{BridgeCommand, FillRefusal};

/// The CLI has as long to take up a picture as the plugin has to answer.
const ATTACH_WAIT_MS: u64 = 25_000;
const ENTER_WAIT_MS: u64 = 100;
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

    /// The person's words that no notice shows whole, or their pictures, are nowhere but in the
    /// box when nothing came of them.
    fn is_only_in_box(&self) -> bool {
        let is_whole = self.images.is_empty() && queue_preview(&self.text) == self.text;
        !is_whole && self.entries.iter().any(|entry| entry.is_person)
    }

    fn bytes(&self) -> usize {
        let entries: usize = self.entries.iter().map(queue::Entry::bytes).sum();
        self.text.len() + queue::images_bytes(&self.images) + entries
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
        asked: Vec<String>,
        over: Left,
        /// Tried next, the last first, when the box holds more than that.
        others: Vec<Left>,
    },
    Saving(usize),
    Attaching {
        index: usize,
        path: String,
    },
    /// The plugin is to say that the words are in the box.
    Filling(Tried),
    Entering(Tried),
}

/// Words that may stand in the box and are to go.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Left {
    words: String,
    /// They were pasted: the box may show them as a paste, or twice.
    is_pasted: bool,
}

impl Left {
    /// A picture's path, or a command: neither ever shows as a paste.
    fn typed(words: &str) -> Self {
        Self {
            words: words.to_owned(),
            is_pasted: false,
        }
    }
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
    untold: Option<Untold>,
    missing: Missing,
    /// The CLI told of a prompt since it started.
    has_told: bool,
    pub(super) unrecorded: Unrecorded,
    /// Stopped between its Enter and its turn, which the CLI cannot stop before it starts.
    is_stop_wanted: bool,
    /// Since when the CLI has a prompt whose turn did not begin yet.
    turn_due: Option<Timestamp>,
    late: Late,
    own: Own,
    refused: Refused,
    /// The plugin let its time go by without a word of the box, and said none since.
    is_silent: bool,
    /// How often it said anything at all.
    heard: u64,
}

impl Delivery {
    pub(super) fn is_going(&self) -> bool {
        self.current.is_some()
    }

    fn stage(&self) -> Option<&Stage> {
        self.current.as_ref().map(|(_, stage)| stage)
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

    /// The queue's entries of what was entered to no effect as far as is known: those whose words
    /// the box holds still, and those the CLI did not tell of though it holds them no more.
    pub(super) fn left_over(&self) -> impl Iterator<Item = &queue::Entry> {
        let untold = self.untold.as_ref();
        let standing = untold.filter(|untold| untold.stands_in_box());
        let standing = standing.map_or(&[][..], Untold::entries);
        self.missing.entries().chain(standing)
    }

    /// The queue's entries of what was entered and the CLI did not tell of, oldest first.
    pub(super) fn unheard(&self) -> impl Iterator<Item = &queue::Entry> {
        let untold = self.untold.as_ref();
        let unheard = untold.filter(|untold| untold.is_unheard());
        let unheard = unheard.map_or(&[][..], Untold::entries);
        self.missing.entries().chain(unheard)
    }

    /// A picture's path went into the box: its markers say when it is in. Only those read from
    /// then on count: what the box showed before may be the message before this one.
    pub(super) fn is_attaching(&self) -> bool {
        matches!(self.stage(), Some(Stage::Attaching { .. }))
    }

    fn forget_box(&mut self) {
        self.leftover = None;
        self.late = Late::default();
        self.own = Own::default();
        self.refused = Refused::default();
        self.has_told = false;
        self.turn_due = None;
        self.is_silent = false;
    }

    /// The plugin said something, whatever it is.
    pub(super) fn plugin_says(&mut self) {
        self.heard += 1;
    }

    pub(super) fn turn_started(&mut self) {
        self.has_told = true;
        self.turn_due = None;
        self.unrecorded.turn_started();
    }

    /// The plugin just said hello: it answers from now on.
    pub(super) fn plugin_is_back(&mut self) {
        self.is_silent = false;
    }

    /// Whether the box is to be emptied before anything goes in.
    fn may_hold_more(&self) -> bool {
        self.leftover.is_some() || !self.late.is_empty() || self.is_silent
    }

    /// The words that may stand there, of messages that did not go in or went another way.
    fn words_left(&self) -> Vec<Left> {
        let words = self
            .leftover
            .as_ref()
            .and_then(|left| left.words.as_deref());
        let mut left = self.late.to_clear();
        left.extend(words.map(Left::typed));
        left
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
            Stage::Filling(_) | Stage::Entering(_) if !outgoing.images.is_empty() => {
                Some(Leftover { words: None })
            }
            _ => None,
        }
    }

    /// What it holds that is not counted elsewhere: the message going in and those waiting.
    pub(super) fn bytes(&self) -> usize {
        let going = self.current.as_ref();
        going.map_or(0, |(outgoing, _)| outgoing.bytes())
            + queue::images_bytes(&self.sent_images)
            + self.late.bytes()
            + self.own.bytes()
            + self.refused.bytes()
            + self.untold.as_ref().map_or(0, Untold::bytes)
            + self.missing.bytes()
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
        let untold = self.delivery.untold.as_ref();
        let entered = self.delivery.unrecorded.entries();
        entered
            .chain(untold.map_or(&[][..], Untold::entries))
            .chain(self.delivery.missing.entries())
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
        let Some(outgoing) = self.outgoing() else {
            return;
        };
        let picture = outgoing.images.first();
        if picture.is_none() && !self.delivery.may_hold_more() {
            return self.type_message();
        }
        // Pictures alone go only where they may be ours. With no words to look for, what no box
        // holds finds out whether it is empty.
        let over = match picture {
            _ if self.delivery.leftover.is_some() => " ".to_owned(),
            Some(picture) if outgoing.text.is_empty() => picture.id.clone(),
            _ => sanitize(&outgoing.text),
        };
        let others = self.delivery.words_left();
        self.clear_before_typing(Left::typed(&over), others, Vec::new());
    }

    fn type_message(&mut self) {
        match self.outgoing() {
            Some(outgoing) if !outgoing.images.is_empty() => self.save_image(0),
            Some(_) => self.enter_words(),
            None => {}
        }
    }

    fn clear_before_typing(&mut self, over: Left, others: Vec<Left>, mut asked: Vec<String>) {
        asked.push(self.empty_box(&over));
        self.stage(Stage::Clearing {
            asked,
            over,
            others,
        });
        self.start_timer(Purpose::Delivery, FILL_WAIT_MS);
    }

    fn box_cleared(
        &mut self,
        is_filled: bool,
        refusal: Option<FillRefusal>,
        over: &Left,
        mut others: Vec<Left>,
    ) {
        self.timers.cancel(Purpose::Delivery);
        // The plugin does not look while a dialog has the keys.
        let has_looked = is_filled || refusal != Some(FillRefusal::Dialog);
        if has_looked && self.delivery.own.is_looked_for(&over.words) && is_filled {
            self.nothing_came_of(&over.words);
        }
        match refusal.filter(|_| !is_filled) {
            Some(FillRefusal::Draft) => match others.pop() {
                // A picture the CLI could not read stays as its path.
                Some(left) => self.clear_before_typing(left, others, Vec::new()),
                None => self.turned_away_by_draft(),
            },
            Some(FillRefusal::Dialog) => self.turned_away_by_dialog(),
            refusal => {
                // Emptied now or before; what could not be asked about is tried again next time.
                if is_filled || refusal == Some(FillRefusal::Absent) {
                    self.delivery.leftover = None;
                    self.delivery.late.is_cleared(self.now);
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

    /// A dialog or a menu of the CLI's own holds the keys.
    fn turned_away_by_dialog(&mut self) {
        let holder = self.holder();
        let turned_away = self.delivery.going().first().map(|entry| entry.id.clone());
        self.fail_delivery(notice::SUBMIT_BLOCKED, "dialog");
        if holder == Holder::Menu {
            self.note_menu(turned_away);
        }
    }

    /// The box holds other words: the person's, unless they are a message that is over.
    fn turned_away_by_draft(&mut self) {
        if self.enter_is_on_its_way() {
            return;
        }
        match self.delivery.own.last() {
            Some(own) => {
                self.note_left();
                self.clear_before_typing(own, Vec::new(), Vec::new());
            }
            None => self.fail_delivery(notice::SUBMIT_BLOCKED, "draft"),
        }
    }

    /// The box holds pictures of the message going in, which goes no further for now.
    fn note_left(&mut self) {
        if let Some(leftover) = self.delivery.left_in_box() {
            self.delivery.leftover = Some(leftover);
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
        // One that did nothing yet comes again, and what follows waits for it.
        let untold = self.delivery.untold.as_ref();
        let is_untold = untold.is_some_and(Untold::is_on_its_way);
        let goes_again = self.delivery.going().first().is_some_and(|entry| {
            entry.is_command()
                || self.delivery.entered_command.is_some()
                || (entry.is_next_step && self.turn.is_running)
        });
        if !is_untold && !(is_recent && goes_again) {
            return false;
        }
        if let Some(outgoing) = self.take_outgoing() {
            if !outgoing.is_command() {
                self.turn.is_awaiting = false;
                self.turn.is_queued_handover = false;
            }
            if is_untold {
                self.queue.put_back(outgoing.entries, false);
                self.next_waits();
            } else {
                self.delivery.going_again = outgoing.entries.first().map(|entry| entry.id.clone());
                self.queue.hold_head(outgoing.entries);
                self.start_timer(Purpose::NextStep, ENTER_SEEN_RETRY_MS);
            }
        }
        true
    }

    /// Takes back what is going in, before its Enter.
    pub(super) fn take_outgoing(&mut self) -> Option<Outgoing> {
        self.timers.cancel(Purpose::Delivery);
        self.note_left();
        self.delivery.current.take().map(|(outgoing, _)| outgoing)
    }

    fn entering(&mut self, tried: Tried) {
        let images = self
            .outgoing()
            .map(|outgoing| outgoing.images.clone())
            .unwrap_or_default();
        self.delivery.sent_images.extend(images);
        self.stage(Stage::Entering(tried));
        self.start_timer(Purpose::Delivery, ENTER_WAIT_MS);
    }

    pub(super) fn delivery_timed_out(&mut self) {
        match self.delivery.stage().cloned() {
            Some(Stage::Clearing {
                asked,
                over,
                others,
            }) => {
                if asked.len() < self.delivery.patience() {
                    self.clear_before_typing(over, others, asked);
                } else {
                    // Nothing else empties the box: it is typed into as it is.
                    self.delivery.is_silent = true;
                    self.type_message();
                }
            }
            Some(Stage::Attaching { .. }) => self.fail_delivery(notice::IMAGE_FAILED, ""),
            Some(Stage::Filling(tried)) => self.words_unanswered(tried),
            Some(Stage::Entering(tried)) if self.might_answer(&tried) => {
                self.forget_sent_images();
                self.words_unanswered(tried);
            }
            Some(Stage::Entering(_)) => self.hand_over(true),
            _ => {}
        }
    }

    /// The pictures of the message going in, which is not entered after all.
    fn forget_sent_images(&mut self) {
        let count = self.outgoing().map_or(0, |outgoing| outgoing.images.len());
        let sent = &mut self.delivery.sent_images;
        sent.truncate(sent.len().saturating_sub(count));
    }

    /// The CLI took a prompt that says `row`. When that ends with the message going in, the person
    /// pressed Enter before we did, and it is not entered again.
    pub(super) fn entered_by_person(&mut self, row: &str) {
        let Some((outgoing, Stage::Filling(tried) | Stage::Entering(tried))) =
            &self.delivery.current
        else {
            return;
        };
        let is_it = !outgoing.is_command()
            && ahead_of(row, &outgoing.text).is_some()
            && (tried.is_pasted || holds(row, &outgoing.text));
        if !is_it || self.is_of_earlier(row) {
            return;
        }
        if let Some(Stage::Filling(tried)) = self.delivery.stage().cloned() {
            self.entering(tried);
        }
        self.timers.cancel(Purpose::Delivery);
        self.hand_over(false);
    }

    /// What the box holds is the CLI's from now on: Enter sends it, or did when the person pressed
    /// it.
    fn hand_over(&mut self, is_pressed: bool) {
        let Some((outgoing, stage)) = self.delivery.current.take() else {
            return;
        };
        let tried = match stage {
            Stage::Entering(tried) => tried,
            _ => Tried::default(),
        };
        let in_its_place = self.delivery.late.texts();
        // A command is not told of as a message is.
        let is_told = !outgoing.is_command();
        self.expect_late(tried.clone().entered(), &outgoing.text, is_told);
        // Busy before the Enter: the turn it starts may be heard of at once.
        // What goes in during a turn starts none of its own: the CLI reads it at its next step,
        // or begins a turn with it once this one ends.
        let is_next_step = outgoing.entries.iter().any(|entry| entry.is_next_step);
        let is_during_turn = (is_next_step || !is_pressed) && self.turn.is_running;
        let is_command = outgoing.is_command();
        if !is_during_turn && !is_command {
            self.note_handover();
            let is_persons = outgoing.entries.iter().any(|entry| entry.is_person);
            if (is_persons || self.person == PersonMessages::AfterTurn) && !outgoing.is_exit() {
                let entries = outgoing.entries.clone();
                self.delivery.unrecorded.entered(entries, &outgoing.text);
            }
        }
        self.entered();
        if is_command {
            let command = Left::typed(&sanitize(&outgoing.text));
            self.delivery.own.note(command, true);
        }
        self.delivery.entered_command = is_command.then(|| outgoing.text.clone());
        self.delivery.entered_at = Some(self.now);
        if is_pressed {
            self.request(Request::Type(ENTER.to_owned()));
        }
        self.follow_enter(&outgoing, &tried, in_its_place);
        if !is_command && self.is_followed(&outgoing.entries) {
            self.note_handed(outgoing.entries, outgoing.text);
        }
        if is_command && !self.turn.is_running && self.queue.has_persons_entry() {
            // It may start a turn, or another conversation: what waits is not to go in before.
            self.delivery.awaited_command = Some(self.log.next());
            self.start_timer(Purpose::NextStep, ENTER_SEEN_MS);
        }
        self.queue.retry_refused();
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
        let Some((going, stage)) = self.delivery.current.clone() else {
            self.leave_entered();
            self.forget_missing();
            self.delivery.is_stop_wanted = self.turn.is_awaiting;
            if self.turn.is_awaiting {
                self.queue.hold();
            }
            return;
        };
        if going.is_command() {
            // What is awaited is the message entered before it.
            self.delivery.is_stop_wanted = self.turn.is_awaiting;
        } else {
            self.turn.is_awaiting = false;
            self.turn.is_queued_handover = false;
        }
        match stage {
            Stage::Filling(tried) => self.take_words_out(tried, &going.text, false),
            Stage::Entering(tried) => {
                self.forget_sent_images();
                self.take_words_out(tried, &going.text, true);
            }
            _ => {}
        }
        if let Some(outgoing) = self.take_back() {
            self.queue.hold_head(outgoing.entries);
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

    /// The conversation or its `claude` is over: whatever is on its way waits again, oldest first.
    /// What was entered and is on no record waits for the person to send it; a crew's goes again
    /// by itself, as nobody may be there.
    pub(super) fn abandon_delivery(&mut self) {
        if let Some((outgoing, _)) = self.delivery.current.take() {
            self.queue.put_back(outgoing.entries, false);
        }
        self.abandon_reach();
        let mut unheard = self.take_unheard();
        let is_held_elsewhere = |entry: &queue::Entry| {
            let entered = self.delivery.unrecorded.entries();
            let mut others = entered.chain(self.queue.entries());
            others.any(|other| other.id == entry.id)
        };
        unheard.retain(|entry| entry.is_person && !is_held_elsewhere(entry));
        self.queue.put_back(unheard, false);
        let entered = self.delivery.unrecorded.take_entries();
        let is_held = self.person == PersonMessages::AfterTurn;
        self.queue.put_back(entered, is_held);
    }

    /// Another `claude` starts, with an empty box. What a crew's conversation entered into the one
    /// before, and that did not tell of, waits again.
    pub(super) fn box_is_gone(&mut self) {
        let unheard = self.take_unheard();
        if self.person != PersonMessages::AfterTurn {
            self.delivery.unrecorded.forget(&unheard);
            self.queue.put_back(unheard, false);
        }
        self.delivery.forget_box();
    }

    fn take_unheard(&mut self) -> Vec<queue::Entry> {
        let entries = self.delivery.unheard().cloned().collect();
        self.forget_entered();
        entries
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

    /// What goes next waits for the person, for the message or the command before it or, a command
    /// itself, for what the terminal asks.
    fn is_head_waiting(&self) -> bool {
        let head = self.queue.entries().first();
        let untold = self.delivery.untold.as_ref();
        self.queue.is_head_failed()
            || self.queue.is_head_held()
            || untold.is_some_and(|untold| untold.holds_back(head))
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
            // The timer is of all that it would not take.
            self.queue.retry_refused();
        }
        // The person may have taken it back: what stood behind it goes.
        self.pump();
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
            if !self.stop_compaction() && !self.interrupts_now(false) {
                self.request(Request::Bridge(BridgeCommand::STOP));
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
