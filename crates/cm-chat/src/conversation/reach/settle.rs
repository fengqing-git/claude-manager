//! A turn that ended with messages handed and unread. Most often the CLI goes on by itself with
//! what it had queued; stopped, it may give the words back to its box, or keep them, or drop
//! them. Whatever it did, they are the next prompt exactly once: a turn that starts is asked for
//! the CLI's own word, and before anything is typed again the plugin looks whether the box holds
//! them. What the box holds is entered as it stands; only words that are nowhere are typed again.

use cm_chat_proto::notice;

use super::super::delivery::Outgoing;
use super::super::timers::Purpose;
use super::super::{Conversation, Request};
use super::{ABSENT_MS, Handed, LOOK_MS, SETTLE_MS, Settling};
use crate::wire::{BridgeCommand, FillMode, FillRefusal};

impl Conversation {
    /// After a turn's end.
    pub(in crate::conversation) fn reach_turn_ended(&mut self, is_stopped: bool) {
        self.reach.interrupt = None;
        self.reach.is_backgrounding = false;
        self.reach.is_compacting = false;
        self.reach.due = None;
        self.timers.cancel(Purpose::Reach);
        self.reach.turn_steps = 0;
        self.hold_after_stop(is_stopped);
        if self.reach.handed.is_empty() {
            return;
        }
        // Busy until that is known, so nothing is sent past it.
        self.turn.is_awaiting = true;
        self.turn.is_queued_handover = true;
        self.reach.settling = Some(Settling::Waiting);
        self.start_timer(Purpose::Settle, SETTLE_MS);
    }

    /// A turn starts: it may be theirs, or another prompt's.
    pub(in crate::conversation) fn reach_turn_started(&mut self) {
        self.reach.turn_steps = 0;
        self.reach.is_stopped = false;
        self.reach.is_compacting = false;
        self.timers.cancel(Purpose::Settle);
        self.reach.settling = None;
        if std::mem::take(&mut self.reach.is_resubmitting) {
            self.take_back_resubmission();
        }
        let (now, steps) = (self.now, self.reach.steps);
        for handed in &mut self.reach.handed {
            handed.at = now;
            handed.steps = steps;
            handed.calls.clear();
            handed.is_pressed = false;
            handed.needs_proof = true;
        }
    }

    /// The new turn put something out, and the CLI said nothing of them: the box is asked.
    pub(super) fn look_for_unproved(&mut self) {
        let is_unproved = self.reach.handed.iter().any(|handed| handed.needs_proof);
        if is_unproved && self.reach.settling.is_none() && !self.delivery.is_going() {
            self.look_at_box(true);
        }
    }

    fn look_at_box(&mut self, is_in_turn: bool) {
        // The CLI gives back all it had queued, as it was entered.
        let words: Vec<&str> = self
            .reach
            .handed
            .iter()
            .filter(|handed| handed.needs_proof || !is_in_turn)
            .map(|handed| handed.text.as_str())
            .collect();
        let words = super::super::typing::sanitize(&words.join("\n"));
        // Held, it leaves the box.
        let text = if self.reach.is_stopped && !is_in_turn {
            " ".to_owned()
        } else {
            words.clone()
        };
        let request_id = self.next_request_id("p");
        self.reach.settling = Some(Settling::Looking {
            request: request_id.clone(),
            is_in_turn,
        });
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id,
            text,
            mode: FillMode::Replace,
            over: Some(words),
        }));
        self.start_timer(Purpose::Settle, LOOK_MS);
    }

    /// The plugin's answer about the box; false when it is not about it.
    pub(in crate::conversation) fn box_looked_at(
        &mut self,
        request_id: &str,
        is_filled: bool,
        refusal: Option<FillRefusal>,
    ) -> bool {
        let Some(Settling::Looking {
            request,
            is_in_turn,
        }) = &self.reach.settling
        else {
            return false;
        };
        if request != request_id {
            return false;
        }
        let is_in_turn = *is_in_turn;
        self.timers.cancel(Purpose::Settle);
        self.reach.settling = None;
        let refusal = refusal.filter(|_| !is_filled);
        let is_in_way = matches!(refusal, Some(FillRefusal::Draft | FillRefusal::Dialog));
        match refusal {
            _ if is_in_turn && !is_filled => self.trust_the_cli(),
            _ if self.reach.is_stopped && (is_filled || is_in_way) => self.keep_held(),
            None if is_filled => self.enter_given_back(),
            Some(_) if is_in_way => self.wait_for_box(),
            _ => {
                self.reach.settling = Some(Settling::Absent);
                self.start_timer(Purpose::Settle, ABSENT_MS);
            }
        }
        true
    }

    pub(in crate::conversation) fn settle_due(&mut self) {
        match self.reach.settling.take() {
            Some(Settling::Waiting) => self.look_at_box(false),
            Some(Settling::Looking { is_in_turn, .. }) if is_in_turn => self.trust_the_cli(),
            Some(Settling::Looking { .. }) => {
                self.reach.settling = Some(Settling::Absent);
                self.start_timer(Purpose::Settle, ABSENT_MS);
            }
            Some(Settling::Absent) if self.reach.is_stopped => self.keep_held(),
            Some(Settling::Absent) => self.type_again(),
            None => {}
        }
    }

    /// The box holds them: it is entered as it stands.
    fn enter_given_back(&mut self) {
        if let Some(batch) = self.batch_again() {
            self.reach.is_resubmitting = !self.turn.is_running;
            self.enter_as_it_stands(Outgoing::from(batch));
        }
    }

    /// They are in the CLI still, which reads them at a step of this turn.
    fn trust_the_cli(&mut self) {
        let steps = self.reach.steps;
        for handed in &mut self.reach.handed {
            handed.needs_proof = false;
            handed.steps = steps;
        }
    }

    /// They are nowhere: typed again, as any message.
    fn type_again(&mut self) {
        self.turn.is_awaiting = false;
        if let Some(batch) = self.batch_again() {
            self.reach.is_resubmitting = true;
            self.turn.is_awaiting = true;
            self.turn.is_queued_handover = true;
            self.start_delivery(Outgoing::from(batch));
        }
    }

    /// The person's own words or a dialog are in the way: first in the queue, they go in once
    /// the box is free.
    fn wait_for_box(&mut self) {
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        if let Some(batch) = self.batch_again() {
            self.put_back_failed(batch.entries, notice::SUBMIT_BLOCKED, "draft");
        }
    }

    /// A turn started while they were going in again: whoever sent it, they are not entered a
    /// second time. They count as handed until the CLI's word says whose turn it is.
    fn take_back_resubmission(&mut self) {
        let Some(outgoing) = self.take_outgoing() else {
            return;
        };
        let is_person = outgoing.entries.iter().any(|entry| entry.is_person);
        let words = super::super::typing::sanitize(&outgoing.text);
        let request_id = self.next_request_id("p");
        // What the box holds of them by now goes, so that the next Enter does not send it.
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id,
            text: " ".to_owned(),
            mode: FillMode::Replace,
            over: Some(words),
        }));
        self.reach.handed.push(Handed {
            entries: outgoing.entries,
            text: outgoing.text,
            is_person,
            at: self.now,
            steps: self.reach.steps,
            calls: Vec::new(),
            row: None,
            is_pressed: true,
            is_interrupted: true,
            needs_proof: true,
        });
    }
}
