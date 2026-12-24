//! A viewer's commands: checked against the contract's limits and the viewer's rights before
//! anything changes, answered once per key, then carried out (`protocol.md`, 指令).

use cm_chat_proto::limits::{MAX_QUEUE, MAX_VIEWER_NAME_CHARS, cut_chars};
use cm_chat_proto::{
    CannotSend, ChatAction, ChatCommandResult, ChatImage, RequestError, SendWhen, Timestamp,
    ViewerRef, ViewerRequest,
};

use super::delivery::Outgoing;
use super::effects::{CommandOutcome, CommandRefused, Request};
use super::input::ViewerCommand;
use super::keys::Kept;
use super::queue;
use super::typing;
use super::wanted;
use super::{Conversation, PersonMessages, Phase};
use crate::wire::BridgeCommand;

/// Whose `send` it is.
#[derive(Debug, Clone, Copy)]
struct Sender {
    is_persons: bool,
    /// The daemon's own, for the next step.
    is_next_step: bool,
}

impl Conversation {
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
        if command.chat != self.chat && self.alias.as_ref() != Some(&command.chat) {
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
        if self.is_ended() {
            return Err(CommandRefused::Ended);
        }
        if let Some(checked) = &checked {
            self.still_as_checked(checked, &command.action)?;
        }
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
                if self.stop_compaction() {
                    // What waits goes once it is over, as after a stopped turn.
                } else if !self.turn.is_running {
                    self.stop_before_turn();
                } else if !self.interrupts_now() {
                    self.request(Request::Bridge(BridgeCommand::Abort { note: None }));
                }
                Ok(ChatCommandResult::Done)
            }
            ChatAction::Answer { card, answer } => {
                self.answer_card(&bounded(viewer), kind, &card, answer)
            }
            ChatAction::SetMode { mode, .. } => self.set_mode(mode),
            ChatAction::SetModel { model } => {
                let outcome = self.set_model(&model);
                self.chosen_by(outcome)
            }
            ChatAction::SetEffort { level } => {
                let outcome = self.set_effort(&level);
                self.chosen_by(outcome)
            }
            ChatAction::Unqueue {
                entry,
                is_back_to_box,
            } => self
                .unqueue(&entry)
                .map(|entry| {
                    if is_back_to_box {
                        // Whole, as it was sent: the box gets it back.
                        ChatCommandResult::Withdrawn {
                            text: entry.text,
                            images: entry.images,
                        }
                    } else {
                        ChatCommandResult::Done
                    }
                })
                .ok_or(CommandRefused::NoEntry),
            ChatAction::Retry => self.retry(),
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

    pub(super) fn queue_entry(
        &mut self,
        key: &str,
        text: &str,
        images: Vec<ChatImage>,
    ) -> queue::Entry {
        queue::Entry {
            id: self.next_item_id("queued"),
            key: key.to_owned(),
            text: text.to_owned(),
            images,
            is_failed: false,
            is_next_step: false,
            is_held: false,
            is_person: true,
            refusals: 0,
        }
    }

    /// One of the daemon's for the next step, or a person's in a conversation where theirs are.
    fn next_step_entry(
        &mut self,
        key: &str,
        text: &str,
        images: Vec<ChatImage>,
        is_daemons: bool,
    ) -> queue::Entry {
        let mut entry = self.queue_entry(key, text, images);
        entry.is_person = !is_daemons;
        entry.is_next_step = is_daemons || self.person != PersonMessages::AfterTurn;
        entry
    }

    /// While Claude works a message waits in the queue, behind anything already there, so that
    /// messages reach it in the order they were written. A slash command goes at once, also during
    /// a turn, unless something of the person's is still to go in: it then waits behind that. One
    /// for the next step goes ahead of those that wait for the turn's end.
    ///
    /// What waits for the person goes along with their next message, at the end of a turn that
    /// runs. What a used-up limit keeps does with one they want sent now, or any once the limit
    /// is over; until then that waits with the rest. Nor does that go with what a plugin or the
    /// daemon sends. A command is no word on any of it: it goes past what waits, which stays.
    fn send(
        &mut self,
        key: &str,
        text: &str,
        images: Vec<ChatImage>,
        when: SendWhen,
        from: Sender,
    ) -> CommandOutcome {
        let text = text.trim();
        let is_command = images.is_empty() && typing::is_command(text);
        if is_command && self.terminal_need().is_some() {
            return Err(CommandRefused::Busy(CannotSend::InTerminal));
        }
        let is_choice = is_command && wanted::is_choice(text);
        let is_now = when == SendWhen::Now;
        let is_busy = self.is_busy();
        // Where what a command goes past begins.
        let kept = self
            .queue
            .kept_but(self.delivery.going_again())
            .filter(|_| is_command);
        let lets_go = if is_command {
            kept.is_none()
        } else {
            self.limit.is_none() || (from.is_persons && (is_now || !self.is_limited()))
        };
        let must_wait = if is_command {
            self.delivery.is_going() || self.queue.has_persons_entry_before(kept)
        } else {
            is_busy || !self.queue.is_empty()
        };
        // Whatever starts the next turn waits for a switch that goes before it.
        let is_after_switch = self.goes_after_switch(is_choice) && self.terminal_need().is_none();
        let must_wait = must_wait || is_after_switch || self.phase != Phase::Active;
        if must_wait && self.queue.len() >= MAX_QUEUE {
            if is_now && lets_go {
                self.send_now();
            }
            return Err(CommandRefused::Busy(CannotSend::QueueFull));
        }
        if !must_wait && self.terminal_need().is_some() {
            return Err(CommandRefused::Busy(CannotSend::InTerminal));
        }
        // Not before it is taken: one turned away leaves the switch as it was.
        if is_choice {
            self.chosen_here();
        }
        if must_wait {
            let entry = self.next_step_entry(key, text, images, from.is_next_step);
            let goes_in = entry.is_next_step;
            if entry.is_person {
                self.queue.release_held();
            }
            let position = match kept {
                Some(at) => self.queue.insert(at, entry),
                None => self.queue.push(entry),
            };
            if lets_go && from.is_persons {
                self.queue.let_go();
            }
            if lets_go && (is_now || !is_busy) {
                self.send_now();
            } else if goes_in {
                self.pump();
            }
            return Ok(ChatCommandResult::Queued { position });
        }
        let entry = self.next_step_entry(key, text, images, from.is_next_step);
        self.start_delivery(Outgoing::from(entry));
        Ok(ChatCommandResult::Done)
    }

    /// Takes one out of the queue. What a failed one kept back goes when a running turn ends, or
    /// a command once the terminal's keys are free. With neither to come it waits for the person,
    /// as that one did.
    fn unqueue(&mut self, id: &str) -> Option<queue::Entry> {
        let (index, entry) = self.queue.remove(id)?;
        self.keys.withdraw(&entry.key, self.now);
        let goes_later =
            self.is_busy() || (self.is_head_command() && self.terminal_need().is_some());
        if entry.is_failed && !entry.is_next_step && (!goes_later || self.limit.is_some()) {
            self.queue.hold_from(index);
        }
        Some(entry)
    }

    /// The failed head, or what a limit keeps, goes again, at once or when a running turn ends.
    /// One with images first clears the box of those an earlier try may have left there; words
    /// alone never take a picture the person may have pasted there.
    fn retry(&mut self) -> CommandOutcome {
        if self.queue.is_head_failed() || self.queue.is_holding() {
            if self.terminal_need().is_some() {
                return Err(CommandRefused::Busy(CannotSend::InTerminal));
            }
            if self.limit.is_none() && self.queue.head_has_images() {
                self.delivery.expect_leftover();
            }
            self.queue.release();
            self.pump();
        }
        Ok(ChatCommandResult::Done)
    }
}

/// A viewer as the others are told of it: a phone's name within its limit.
fn bounded(mut viewer: ViewerRef) -> ViewerRef {
    viewer.name = viewer
        .name
        .map(|name| cut_chars(&name, MAX_VIEWER_NAME_CHARS).to_owned());
    viewer
}
