//! A viewer's commands: checked as [`crate::conversation::Conversation`] checks them, answered
//! once per key, then carried out. What the viewer reads of a refusal is the same.

use cm_chat_proto::limits::{MAX_QUEUE, MAX_VIEWER_NAME_CHARS, cut_chars};
use cm_chat_proto::{
    CannotSend, CardState, ChatAction, ChatCommandResult, ChatImage, ChatRef, ItemBody,
    RequestError, SendWhen, Timestamp, ViewerRef, ViewerRequest,
};

use super::AgyConversation;
use super::stop::Why;
use crate::agy::controls::Controls;
use crate::agy::{plan, slash};
use crate::conversation::keys::Kept;
use crate::conversation::queue::{Batch, Entry};
use crate::conversation::{
    Checked, CommandOutcome, CommandRefused, PersonMessages, ViewerCommand, WantedSwitch,
};

/// Whose `send` it is.
#[derive(Debug, Clone, Copy)]
struct Sender {
    is_persons: bool,
    /// The daemon's own, for the next step.
    is_next_step: bool,
}

impl AgyConversation {
    pub(super) fn on_command(
        &mut self,
        given: ViewerCommand,
        is_next_step: bool,
    ) -> CommandOutcome {
        let ViewerCommand {
            viewer,
            kind,
            is_persons,
            capabilities,
            command,
            images,
            checked,
        } = given;
        command.validate()?;
        command.check_rights(&capabilities)?;
        if !self.goes_by(&command.chat) {
            return Err(CommandRefused::OtherChat);
        }
        match self.keys.result_of(&command.key, self.now) {
            Some(Kept::Result(result)) => return Ok(result),
            Some(Kept::Card(card)) => {
                // The card as it now stands; one memory let go of is gone for good.
                let item = self.items.get(&card).map(|entry| entry.item.clone());
                return item
                    .map(|item| ChatCommandResult::AlreadyAnswered { item })
                    .ok_or(CommandRefused::NoCard);
            }
            None => {}
        }
        if self.is_ended() || self.is_closing {
            return Err(CommandRefused::Ended);
        }
        if let Some(checked) = &checked {
            self.still_as_checked(checked, &command.action)?;
        }
        self.controls.may_tell_again();
        let outcome = match command.action {
            ChatAction::Send {
                text,
                images: ids,
                when,
            } => {
                let is_resolved = ids.len() == images.len()
                    && ids.iter().zip(&images).all(|(id, image)| *id == image.id);
                if !is_resolved {
                    return Err(RequestError::Invalid("images").into());
                }
                let from = Sender {
                    is_persons,
                    is_next_step,
                };
                self.send(&command.key, &text, images, when, from)
            }
            ChatAction::Stop => {
                self.stop_for_person();
                Ok(ChatCommandResult::Done)
            }
            ChatAction::Answer { card, answer } => {
                let viewer = bounded(viewer);
                self.answer_card(&command.key, &viewer, kind, &capabilities, &card, answer)
            }
            ChatAction::SetMode { mode, .. } => {
                let was_unheard = self.controls.is_unheard();
                let chosen = self.chosen(|controls| controls.set_mode(mode));
                if was_unheard && !self.controls.is_unheard() {
                    // That is a word on what the app itself says. Theirs waits for another one.
                    self.queue.release_held();
                    self.queue.bring_daemons_forward();
                    self.hold_for_plan();
                }
                chosen
            }
            ChatAction::SetModel { model } => self.chosen(|controls| controls.set_model(&model)),
            ChatAction::SetEffort { level } => self.chosen(|controls| controls.set_effort(&level)),
            ChatAction::Unqueue {
                entry,
                is_back_to_box,
            } => self
                .unqueue(&entry)
                .map(|entry| {
                    if is_back_to_box {
                        ChatCommandResult::Withdrawn {
                            text: entry.text,
                            images: entry.images,
                        }
                    } else {
                        ChatCommandResult::Done
                    }
                })
                .ok_or(CommandRefused::NoEntry),
            ChatAction::Retry => {
                self.person_goes_on();
                if self.queue.is_head_failed() || self.queue.is_holding() {
                    // Behind a stop that is a word too.
                    self.queue.release_held();
                    self.release();
                }
                Ok(ChatCommandResult::Done)
            }
        };
        if let Ok(result) = &outcome {
            self.keys.remember(&command.key, self.now, result);
        }
        outcome
    }

    /// Whether a command came under `key` within the hour: sent again it does nothing.
    pub fn has_taken(&mut self, now: Timestamp, key: &str) -> bool {
        self.keys.result_of(key, now).is_some()
    }

    /// Also by the names it had before the program gave it one.
    pub(super) fn goes_by(&self, chat: &ChatRef) -> bool {
        self.chat == *chat || self.aliases.contains(chat)
    }

    /// A choice for the next message: `agy` is told it as soon as no turn runs.
    fn chosen(
        &mut self,
        choose: impl FnOnce(&mut Controls) -> Result<(), CommandRefused>,
    ) -> CommandOutcome {
        choose(&mut self.controls)?;
        Ok(ChatCommandResult::Done)
    }

    /// `SwitchWhenIdle`: the conversation this one was opened from asks for its choice.
    pub(super) fn want_switch(&mut self, wanted: WantedSwitch) -> CommandOutcome {
        if self.is_ended() || self.is_closing {
            return Err(CommandRefused::Ended);
        }
        self.controls.want(wanted);
        Ok(ChatCommandResult::Done)
    }

    /// A command checked outside the engine is carried out only while the conversation still
    /// stands as the check saw it.
    fn still_as_checked(
        &self,
        checked: &Checked,
        action: &ChatAction,
    ) -> Result<(), CommandRefused> {
        let controls = self.controls.view();
        let switching_to = controls
            .switching
            .as_ref()
            .and_then(|switching| switching.mode);
        if controls.mode != checked.mode || switching_to != checked.switching_to {
            return Err(CommandRefused::ModeChanged);
        }
        let (Some(expected), ChatAction::Answer { card, .. }) = (&checked.card, action) else {
            return Ok(());
        };
        // One no longer waiting answers how it stands, whatever it asked.
        let waiting = self
            .items
            .get(card)
            .and_then(|entry| match &entry.item.body {
                ItemBody::Card(current) if current.state == CardState::Pending => {
                    Some(&current.ask)
                }
                _ => None,
            });
        match waiting {
            Some(ask) if ask != expected => Err(CommandRefused::CardChanged),
            _ => Ok(()),
        }
    }

    pub(super) fn queue_entry(&mut self, key: &str, text: &str, images: Vec<ChatImage>) -> Entry {
        Entry {
            id: self.next_item_id("queued"),
            key: key.to_owned(),
            text: text.to_owned(),
            images,
            is_failed: false,
            is_next_step: false,
            is_held: false,
            is_person: true,
            refusals: 0,
            in_vain: 0,
        }
    }

    /// While a turn runs a message waits in the queue, behind anything already there, so that
    /// messages reach the model in the order they were written; one for the next step goes ahead
    /// of those that wait for the turn's end.
    ///
    /// What waits for the person goes along with their next message. What a used-up limit keeps
    /// does with one they want sent now, or any once the limit is over; until then that waits
    /// with the rest. Nor does it go with what a plugin or the daemon sends.
    fn send(
        &mut self,
        key: &str,
        text: &str,
        images: Vec<ChatImage>,
        when: SendWhen,
        from: Sender,
    ) -> CommandOutcome {
        let is_now = when == SendWhen::Now;
        let is_busy = self.is_busy();
        // The person says first how it goes on from a plan.
        let is_held = from.is_next_step && self.plans.is_waiting();
        let must_wait = is_busy
            || is_held
            || self.stopping.is_some()
            || !self.is_open()
            || !self.controls.is_settled()
            || self.controls.has_given_way()
            || !self.queue.is_empty();
        let lets_go = if from.is_persons {
            is_now || !self.is_limited()
        } else {
            self.limit.is_none() && !self.keeps_persons()
        };
        if must_wait && self.queue.len() >= MAX_QUEUE {
            if is_now && lets_go {
                if from.is_persons {
                    self.person_goes_on();
                }
                self.send_now();
            }
            return Err(CommandRefused::Busy(CannotSend::QueueFull));
        }
        if from.is_persons {
            self.person_goes_on();
        } else if self.controls.is_unheard() {
            self.wants_look();
        }
        let mut entry = self.queue_entry(key, text.trim(), images);
        entry.is_person = !from.is_next_step;
        let is_told_now = from.is_next_step || when == SendWhen::NextStep;
        entry.is_next_step =
            self.is_for_next_step(&entry) || (is_told_now && !slash::needs_own_turn(&entry.text));
        entry.is_held = is_held;
        if !must_wait {
            let alone = Batch {
                text: entry.text.clone(),
                images: entry.images.clone(),
                entries: vec![entry],
            };
            self.hand_over(alone, false, false);
            return Ok(ChatCommandResult::Done);
        }
        if entry.is_person {
            self.queue.release_held();
        }
        if !from.is_persons {
            self.queue.retry_refused();
        } else if lets_go {
            self.let_go();
        } else if entry.is_next_step && self.queue.is_holding() {
            // What waits there was said before it.
            entry.is_next_step = false;
            self.urgent.push(entry.id.clone());
        }
        let position = self.queue.push_behind_own(entry);
        if lets_go && (is_now || !is_busy) {
            self.send_now();
        }
        Ok(ChatCommandResult::Queued { position })
    }

    /// What the person said elsewhere than in the box, as if it had been typed there.
    pub(super) fn send_words(&mut self, key: &str, words: &str) -> CommandOutcome {
        let from = Sender {
            is_persons: true,
            is_next_step: false,
        };
        self.send(key, words, Vec::new(), SendWhen::default(), from)
    }

    /// Whether a message of the person's goes to the model while it works.
    pub(super) fn is_for_next_step(&self, entry: &Entry) -> bool {
        self.person != PersonMessages::AfterTurn && !slash::needs_own_turn(&entry.text)
    }

    /// `TellNow`: what the person has waiting goes to the model while it works. What needs a turn
    /// of its own waits on, and so does what the turn does not take.
    pub(super) fn tell_now(&mut self) {
        self.is_kept_for_mode = false;
        self.queue.release_held();
        self.queue.release();
        self.queue
            .bring_forward(|entry| slash::needs_own_turn(&entry.text));
        self.queue.bring_daemons_forward();
        self.hold_for_plan();
    }

    /// Something of the person's waits for them.
    fn keeps_persons(&self) -> bool {
        let mut entries = self.queue.entries().iter();
        entries.any(|entry| entry.is_person && entry.is_failed)
    }

    /// All of the person's waits for them, and what the app itself says goes before it.
    pub(super) fn hold_persons(&mut self) {
        self.is_kept_for_mode &= self.queue.is_holding();
        self.note_urgent();
        self.queue.hold_persons();
    }

    /// The same, for `agy` would not be set to the mode it was to go in.
    pub(super) fn hold_for_mode(&mut self) {
        let was_going = self.queue.has_persons_entry() && !self.queue.is_holding();
        self.hold_persons();
        self.is_kept_for_mode = self.queue.is_holding();
        if was_going {
            self.persons_did_not_go();
        }
    }

    /// Nothing at all goes before the person's next word: the mode it was to go in is no more.
    pub(super) fn hold_for_word(&mut self) {
        self.goes_no_more();
        self.note_urgent();
        self.queue.hold_for_word();
        self.is_kept_for_mode = self.queue.is_holding();
    }

    fn note_urgent(&mut self) {
        let entries = self.queue.entries().iter();
        let urgent = entries.filter(|entry| entry.is_person && entry.is_next_step);
        self.urgent.extend(urgent.map(|entry| entry.id.clone()));
    }

    /// The person sends what waits for them, and what would not go.
    pub(super) fn release(&mut self) {
        let kept = self.queue.kept_but(None);
        self.queue.release();
        self.goes_on_from(kept);
    }

    /// What waits for the person goes along with what they say now, and what is to be tried again.
    fn let_go(&mut self) {
        let kept = self.queue.kept_but(None);
        self.queue.let_go();
        self.queue.retry_refused();
        self.goes_on_from(kept);
    }

    /// What stands from `kept` on waits for the person no more: what was for the next step is so
    /// once more, and whatever they say from now on goes behind it.
    fn goes_on_from(&mut self, kept: Option<usize>) {
        let Some(kept) = kept else { return };
        self.is_kept_for_mode = false;
        let urgent = std::mem::take(&mut self.urgent);
        let entries = self.queue.entries().iter().skip(kept);
        let goes_first: Vec<String> = entries
            .filter(|entry| self.is_for_next_step(entry) || urgent.contains(&entry.id))
            .map(|entry| entry.id.clone())
            .collect();
        self.queue
            .bring_forward(|entry| !goes_first.contains(&entry.id));
        self.queue.bring_daemons_forward();
    }

    /// Sends what waits without waiting for the turn: one that runs is stopped, unless the model
    /// said all it had to, and once it is the queue goes on. With none the head goes now, also
    /// after it failed or was kept.
    fn send_now(&mut self) {
        if self.is_open() && self.turn.is_running() {
            if self.is_read_at_once() {
                return;
            }
            if !self.queue.is_head_next_step() {
                self.release();
            }
            self.stop(Why::Message);
        } else {
            self.release();
        }
    }

    /// Takes one out of the queue. What a failed one kept back goes when a turn that runs ends,
    /// unless its mode is what it waits for; with none to end it waits for the person, as that
    /// one did.
    fn unqueue(&mut self, id: &str) -> Option<Entry> {
        let (index, entry) = self.queue.remove(id)?;
        self.keys.withdraw(&entry.key, self.now);
        if plan::is_yes(&entry.text) {
            self.yes_is_off();
        }
        if entry.is_failed && !entry.is_next_step {
            if !self.is_busy() || self.limit.is_some() || self.is_kept_for_mode {
                self.queue.hold_from(index);
            } else {
                self.goes_on_from(Some(index));
            }
        }
        Some(entry)
    }
}

/// A viewer as the others are told of it: a phone's name within its limit.
fn bounded(mut viewer: ViewerRef) -> ViewerRef {
    viewer.name = viewer
        .name
        .map(|name| cut_chars(&name, MAX_VIEWER_NAME_CHARS).to_owned());
    viewer
}
