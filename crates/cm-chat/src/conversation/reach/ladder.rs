//! The ladder while a person's message is unread: what runs goes to the background, then the
//! turn is stopped. Looked at after every input, and when its next rung is due.

use cm_chat_proto::Timestamp;

use super::super::menu::Holder;
use super::super::timers::Purpose;
use super::super::turn::{later, millis_between};
use super::super::{Conversation, PersonMessages, Request};
use super::{
    ABORT_WAIT_MS, BACKGROUND_AFTER_MS, BACKGROUND_KEY, BACKGROUND_RAN_MS, INTERRUPT_AFTER_MS,
    INTERRUPT_BY_MS, INTERRUPT_WORDS_AFTER_MS, Interrupt, KEPT_WHOLE, KEPT_WHOLE_MS, MAX_ABORTS,
    NOTE, Proof,
};
use crate::wire::BridgeCommand;

/// The CLI's key moves these to the background while they run in the foreground.
fn is_backgroundable(tool: &str, input: Option<&serde_json::Value>) -> bool {
    let is_background = input.and_then(|input| input.get("run_in_background"))
        == Some(&serde_json::Value::Bool(true));
    matches!(tool, "Bash" | "Agent" | "Task") && !is_background
}

impl Conversation {
    /// Something holds the terminal, or the CLI compacts: nothing is done to the turn.
    fn is_ladder_held(&self) -> bool {
        self.reach.compacting_since.is_some()
            || self.menu.is_some()
            || self.holder() != Holder::Turn
    }

    /// The clocks of what was handed stand still while the ladder is held.
    fn follow_hold(&mut self) {
        match (self.is_ladder_held(), self.reach.held_since) {
            (true, None) => self.reach.held_since = Some(self.now),
            (false, Some(since)) => {
                let held = millis_between(since, self.now);
                self.reach.held_since = None;
                for handed in &mut self.reach.handed {
                    let at = later(handed.at, held);
                    handed.at = at.min(self.now);
                }
            }
            _ => {}
        }
    }

    /// Takes the rung that is due, and waits for the next.
    pub(in crate::conversation) fn climb(&mut self) {
        if self.person != PersonMessages::AtOnce {
            return;
        }
        self.follow_hold();
        let is_idle = !self.reach.has_person()
            || self.reach.held_since.is_some()
            || self.reach.interrupt.is_some()
            || self.reach.is_settling();
        if is_idle {
            self.wait_for_rung(None);
            return;
        }
        let background = self.background_due();
        let interrupt = self.interrupt_due();
        if interrupt.is_some_and(|due| due <= self.now) {
            self.interrupt(false);
            self.wait_for_rung(None);
            return;
        }
        if background.is_some_and(|due| due <= self.now) && !self.delivery.is_going() {
            self.press_background();
        }
        let next = [self.background_due(), interrupt]
            .into_iter()
            .flatten()
            .min();
        self.wait_for_rung(next);
    }

    fn wait_for_rung(&mut self, due: Option<Timestamp>) {
        if self.reach.due == due {
            return;
        }
        self.reach.due = due;
        self.timers.cancel(Purpose::Reach);
        if let Some(due) = due {
            self.start_timer(Purpose::Reach, millis_between(self.now, due).max(1));
        }
    }

    pub(in crate::conversation) fn rung_due(&mut self) {
        self.reach.due = None;
        let is_unread = self.has_unread();
        match &mut self.reach.interrupt {
            Some(interrupt) if interrupt.tries < MAX_ABORTS && is_unread => {
                interrupt.tries += 1;
                self.abort_for_person(false);
                self.start_timer(Purpose::Reach, ABORT_WAIT_MS);
            }
            // It would not stop: the message is read at its next step, as any, or was by now.
            Some(_) => self.reach.interrupt = None,
            None => {}
        }
    }

    /// When what runs goes to the background for a message that was not followed by the key yet.
    fn background_due(&self) -> Option<Timestamp> {
        let first = self
            .reach
            .handed
            .iter()
            .filter(|handed| handed.is_person && !handed.is_pressed)
            .filter(|handed| handed.proof == Proof::Step)
            .map(|handed| handed.at)
            .min()?;
        // Every one that runs moves at once: the one that started last must have run long enough.
        let started = self
            .running_calls()
            .filter(|(_, tool, input, _)| is_backgroundable(tool, *input))
            .map(|(.., started)| started)
            .max()?;
        Some(later(first, BACKGROUND_AFTER_MS).max(later(started, BACKGROUND_RAN_MS)))
    }

    fn press_background(&mut self) {
        self.request(Request::Type(BACKGROUND_KEY.to_owned()));
        self.reach.is_backgrounding = true;
        for handed in &mut self.reach.handed {
            handed.is_pressed = true;
        }
    }

    fn interrupt_due(&self) -> Option<Timestamp> {
        let first = self
            .reach
            .handed
            .iter()
            .filter(|handed| handed.is_person && !handed.is_interrupted)
            .min_by_key(|handed| handed.at)?;
        let mut due = if self.running_calls().next().is_some() {
            later(first.at, INTERRUPT_AFTER_MS)
        } else {
            // Once a call ended the next step reads it.
            let quiet_since = self
                .last_call_ended()
                .map_or(first.at, |ended| ended.max(first.at));
            later(quiet_since, INTERRUPT_WORDS_AFTER_MS)
        };
        // A step that may read it runs, and has put out nothing yet.
        if let Some(step_at) = self.reach.step_at
            && self.reach.steps > first.steps
            && !self.reach.has_output
        {
            let by = later(first.at, INTERRUPT_BY_MS);
            due = due.max(later(step_at, INTERRUPT_AFTER_MS)).min(by);
        }
        let is_kept_whole = self
            .running_calls()
            .any(|(_, tool, ..)| tool.starts_with(KEPT_WHOLE));
        if is_kept_whole {
            due = due.max(later(first.at, KEPT_WHOLE_MS));
        }
        Some(due)
    }

    /// Stops the turn for what was handed, or because the person said so as well (`is_stop`).
    fn interrupt(&mut self, is_stop: bool) {
        self.reach.interrupt = Some(Interrupt { tries: 1 });
        self.reach.is_cut_for_message = true;
        for handed in &mut self.reach.handed {
            handed.is_interrupted = true;
        }
        self.abort_for_person(is_stop);
        self.reach.due = None;
        self.start_timer(Purpose::Reach, ABORT_WAIT_MS);
    }

    /// By the time the plugin hears of it the turn may be over, and the next one the message's own:
    /// only a stop is for whatever runs then.
    fn abort_for_person(&mut self, is_stop: bool) {
        let turn = (!is_stop).then(|| self.turn.id.clone());
        self.request(Request::Bridge(BridgeCommand::Abort {
            turn,
            note: Some(NOTE.to_owned()),
        }));
    }

    /// Something of the person's waits, handed or not.
    fn has_unread(&self) -> bool {
        self.reach.has_person() || self.queue.has_person()
    }

    /// "Send now" and a stop, with a message handed and unread: the ladder's last rung at once.
    pub(in crate::conversation) fn interrupts_now(&mut self, is_stop: bool) -> bool {
        let is_for_message =
            self.person == PersonMessages::AtOnce && self.turn.is_running && self.has_unread();
        if is_for_message && self.reach.interrupt.is_none() {
            self.interrupt(is_stop);
        }
        self.reach.is_cut_for_message &= !is_stop;
        is_for_message
    }
}
