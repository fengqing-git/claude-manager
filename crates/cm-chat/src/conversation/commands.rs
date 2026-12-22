//! A viewer's commands: checked against the contract's limits and the viewer's rights before
//! anything changes, answered once per key, then carried out (`protocol.md`, 指令).

use cm_chat_proto::limits::{MAX_QUEUE, MAX_VIEWER_NAME_CHARS, cut_chars};
use cm_chat_proto::{
    CannotSend, ChatAction, ChatCommandResult, ChatImage, RequestError, SendWhen, ViewerRef,
    ViewerRequest,
};

use super::delivery::Outgoing;
use super::effects::{CommandOutcome, CommandRefused, Request};
use super::input::ViewerCommand;
use super::keys::Kept;
use super::queue;
use super::typing;
use super::{Conversation, PersonMessages, Phase};
use crate::wire::BridgeCommand;

impl Conversation {
    pub(super) fn on_command(
        &mut self,
        given: ViewerCommand,
        is_next_step: bool,
    ) -> CommandOutcome {
        let ViewerCommand {
            viewer,
            kind,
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
                self.send(&command.key, &text, images, when, is_next_step)
            }
            ChatAction::Stop => {
                if !self.turn.is_running {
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
            ChatAction::SetModel { model } => self.set_model(&model),
            ChatAction::SetEffort { level } => self.set_effort(&level),
            ChatAction::Unqueue {
                entry,
                is_back_to_box,
            } => self
                .queue
                .remove(&entry)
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
    fn send(
        &mut self,
        key: &str,
        text: &str,
        images: Vec<ChatImage>,
        when: SendWhen,
        is_next_step: bool,
    ) -> CommandOutcome {
        let text = text.trim();
        let is_command = images.is_empty() && typing::is_command(text);
        if is_command && self.terminal_need().is_some() {
            return Err(CommandRefused::Busy(CannotSend::InTerminal));
        }
        let is_now = when == SendWhen::Now;
        let is_busy = self.is_busy();
        let must_wait = if is_command {
            self.delivery.is_going() || self.queue.has_persons_entry()
        } else {
            is_busy || !self.queue.is_empty()
        };
        if must_wait || self.phase != Phase::Active {
            if self.queue.len() >= MAX_QUEUE {
                if is_now {
                    self.send_now();
                }
                return Err(CommandRefused::Busy(CannotSend::QueueFull));
            }
            let entry = self.next_step_entry(key, text, images, is_next_step);
            let goes_in = entry.is_next_step;
            if entry.is_person {
                self.queue.release_held();
            }
            let position = self.queue.push(entry);
            if is_now || !is_busy {
                self.send_now();
            } else if goes_in {
                self.pump();
            }
            return Ok(ChatCommandResult::Queued { position });
        }
        if self.terminal_need().is_some() {
            return Err(CommandRefused::Busy(CannotSend::InTerminal));
        }
        let entry = self.next_step_entry(key, text, images, is_next_step);
        self.start_delivery(Outgoing::from(entry));
        Ok(ChatCommandResult::Done)
    }

    /// The failed head goes again, at once or when a running turn ends. One with images first
    /// clears the box of those an earlier try may have left there; words alone never take a
    /// picture the person may have pasted there.
    fn retry(&mut self) -> CommandOutcome {
        if self.queue.is_head_failed() {
            if self.terminal_need().is_some() {
                return Err(CommandRefused::Busy(CannotSend::InTerminal));
            }
            if self.queue.head_has_images() {
                self.delivery.expect_leftover();
            }
            self.queue.retry_head();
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
