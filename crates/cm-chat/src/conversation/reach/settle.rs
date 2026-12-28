//! A turn that ended with messages handed and unread. Most often the CLI goes on by itself with
//! what it had queued; stopped, it may give the words back to its box, or keep them, or drop
//! them. Whatever it did, they are the next prompt exactly once: a turn that starts is asked for
//! the CLI's own word, and before anything is typed again the plugin looks whether the box holds
//! them. What the box holds is entered as it stands; only words that are nowhere are typed again.
//! The last may stand there alone, whose Enter did nothing ([`super::super::delivery`]).

use cm_chat_proto::notice;

use super::super::delivery::{Gone, MAX_ASKED, Outgoing};
use super::super::timers::Purpose;
use super::super::typing::sanitize;
use super::super::unrecorded::Heard;
use super::super::{Conversation, Request};
use super::{ABSENT_MS, Handed, LOOK_MS, Proof, SETTLE_MS, Settling, Sought};
use crate::wire::{BridgeCommand, FillMode, FillRefusal};

impl Sought {
    fn all(is_in_turn: bool) -> Self {
        Self {
            is_in_turn,
            is_last_alone: false,
        }
    }

    fn takes(self, handed: &Handed, is_last: bool) -> bool {
        if self.is_last_alone {
            is_last
        } else {
            handed.proof == Proof::Look || !self.is_in_turn
        }
    }
}

impl Conversation {
    /// After a turn's end.
    pub(in crate::conversation) fn reach_turn_ended(&mut self, is_stopped: bool) {
        self.reach.interrupt = None;
        self.reach.is_backgrounding = false;
        self.compaction_over();
        self.reach.due = None;
        self.timers.cancel(Purpose::Reach);
        self.reach.turn_steps = 0;
        let is_for_message = std::mem::take(&mut self.reach.is_cut_for_message);
        self.hold_after_stop(is_stopped, is_for_message);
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
        self.compaction_over();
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
            handed.proof = Proof::Look;
        }
    }

    /// The new turn put something out, and the CLI said nothing of them: the box is asked.
    pub(super) fn look_for_unproved(&mut self) {
        let mut handed = self.reach.handed.iter();
        let is_unproved = handed.any(|handed| handed.proof == Proof::Look);
        if is_unproved && self.reach.settling.is_none() && !self.delivery.is_going() {
            self.look_at_box(Sought::all(true), Vec::new());
        }
    }

    /// The words the box may hold: the CLI gives back all it had queued, as it was entered.
    fn words_sought(&self, sought: Sought) -> String {
        let handed = &self.reach.handed;
        let count = handed.len();
        let is_sought = |(at, handed): &(usize, &Handed)| sought.takes(handed, at + 1 == count);
        let words: Vec<&str> = handed
            .iter()
            .enumerate()
            .filter(is_sought)
            .map(|(_, handed)| handed.text.as_str())
            .collect();
        sanitize(&words.join("\n"))
    }

    fn look_at_box(&mut self, sought: Sought, mut asked: Vec<String>) {
        let words = self.words_sought(sought);
        // Held, it leaves the box.
        let text = if self.reach.is_stopped && !sought.is_in_turn {
            " ".to_owned()
        } else {
            words.clone()
        };
        let request_id = self.next_request_id("p");
        asked.push(request_id.clone());
        self.reach.settling = Some(Settling::Looking { asked, sought });
        self.request(Request::Bridge(BridgeCommand::FillPrompt {
            request_id,
            text,
            mode: FillMode::Replace,
            over: Some(words),
            is_pasted: false,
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
        let Some(Settling::Looking { asked, sought }) = &self.reach.settling else {
            return false;
        };
        if !asked.iter().any(|id| id == request_id) {
            return false;
        }
        let sought = *sought;
        self.timers.cancel(Purpose::Settle);
        self.reach.settling = None;
        let refusal = refusal.filter(|_| !is_filled);
        let is_in_way = matches!(refusal, Some(FillRefusal::Draft | FillRefusal::Dialog));
        match refusal {
            Some(FillRefusal::Draft) if self.last_may_stand_alone(sought) => {
                let sought = Sought {
                    is_last_alone: true,
                    ..sought
                };
                self.look_at_box(sought, Vec::new());
            }
            Some(FillRefusal::Absent) if sought.is_in_turn => self.trust_the_cli(Gone::Empty),
            Some(FillRefusal::Draft) if sought.is_in_turn => self.trust_the_cli(Gone::Else),
            _ if sought.is_in_turn && !is_filled => self.trust_the_cli(Gone::Unseen),
            None if is_filled && self.reach.is_stopped => self.keep_held(),
            None if is_filled => self.enter_given_back(sought),
            Some(_) if is_in_way => self.wait_for_box(),
            _ => {
                self.reach.settling = Some(Settling::Absent);
                self.start_timer(Purpose::Settle, ABSENT_MS);
            }
        }
        true
    }

    /// The CLI compacts the conversation, or just did, and goes on with what it had queued once
    /// that is over: it has a moment again. False when nothing is to settle.
    pub(super) fn settle_anew(&mut self) -> bool {
        let is_settling = self.reach.is_settling();
        if is_settling {
            self.reach.settling = Some(Settling::Waiting);
            self.start_timer(Purpose::Settle, SETTLE_MS);
        }
        is_settling
    }

    pub(in crate::conversation) fn settle_due(&mut self) {
        if self.is_compacting_alone() && self.settle_anew() {
            return;
        }
        match self.reach.settling.take() {
            Some(Settling::Waiting) => self.look_at_box(Sought::all(false), Vec::new()),
            Some(Settling::Looking { sought, .. }) if sought.is_in_turn => {
                self.trust_the_cli(Gone::Unseen);
            }
            // Slow, it says so yet: typed again beside it they could go twice.
            Some(Settling::Looking { asked, sought }) if asked.len() < MAX_ASKED => {
                self.look_at_box(sought, asked);
            }
            Some(Settling::Looking { asked, sought }) => {
                let words = self.words_sought(sought);
                self.box_unknown(asked, &words);
                self.reach.settling = Some(Settling::Absent);
                self.start_timer(Purpose::Settle, ABSENT_MS);
            }
            Some(Settling::Absent) if self.reach.is_stopped => self.keep_held(),
            Some(Settling::Absent) => self.type_again(),
            None => {}
        }
    }

    /// Not all of them are in the box. The last was entered to no effect as far as is known.
    fn last_may_stand_alone(&self, sought: Sought) -> bool {
        let handed = &self.reach.handed;
        !sought.is_last_alone
            && handed.len() > 1
            && handed.last().is_some_and(|last| last.row.is_none())
    }

    /// What was going in as the turn ended waits for what goes in again now.
    fn make_way(&mut self) {
        if let Some(outgoing) = self.take_out_of_box() {
            self.queue.put_first(outgoing.entries);
        }
    }

    /// The box holds what was looked for: it is entered as it stands.
    fn enter_given_back(&mut self, sought: Sought) {
        self.make_way();
        let count = self.reach.handed.len();
        let mut others = Vec::new();
        for (at, handed) in std::mem::take(&mut self.reach.handed)
            .into_iter()
            .enumerate()
        {
            if sought.takes(&handed, at + 1 == count) {
                self.reach.handed.push(handed);
            } else {
                others.push(handed);
            }
        }
        if let Some(batch) = self.batch_again() {
            self.reach.is_resubmitting = !self.turn.is_running;
            self.reach.heard_before = Heard::Nothing;
            self.reach.row_before = None;
            self.enter_as_it_stands(Outgoing::from(batch));
        }
        if sought.is_in_turn {
            self.reach.handed = others;
            self.trust_the_cli(Gone::Else);
            return;
        }
        // They are nowhere, and go in again behind it.
        for mut handed in others {
            handed.was_in_vain();
            self.queue.put_first(handed.entries);
        }
    }

    /// What the CLI told that it took it has still, and reads at a step of this turn. It never had
    /// those it did not tell of, which the box holds no more either: `gone`, they go in anew.
    fn trust_the_cli(&mut self, gone: Gone) {
        let steps = self.reach.steps;
        let mut unheard = Vec::new();
        let handed = self.reach.handed.iter_mut();
        for handed in handed.filter(|handed| handed.proof == Proof::Look) {
            handed.steps = steps;
            handed.proof = Proof::Step;
            match handed.heard {
                Heard::Nothing => unheard.push((handed.outgoing(), handed.at)),
                Heard::Lost => {}
                Heard::Told => handed.proof = Proof::Row,
            }
        }
        for (outgoing, at) in unheard {
            self.words_are_gone(outgoing, false, at, gone);
        }
    }

    /// They are nowhere: typed again, as any message.
    fn type_again(&mut self) {
        self.make_way();
        self.turn.is_awaiting = false;
        if let Some(batch) = self.batch_again() {
            self.reach.is_resubmitting = true;
            self.turn.is_awaiting = true;
            self.turn.is_queued_handover = true;
            self.start_delivery(Outgoing::from(batch));
        }
    }

    /// The person's own words or a dialog are in the way, or only some of them, which the CLI gave
    /// back: first in the queue, they go in once the box is free.
    fn wait_for_box(&mut self) {
        let handed = self.reach.handed.iter();
        let texts: Vec<String> = handed.map(|handed| handed.text.clone()).collect();
        for text in &texts {
            self.may_stand_there(text);
        }
        if self.reach.is_stopped {
            return self.keep_held();
        }
        self.turn.is_awaiting = false;
        self.turn.is_queued_handover = false;
        if let Some(batch) = self.batch_again() {
            self.put_back_failed(batch.entries, notice::SUBMIT_BLOCKED, "draft");
        }
    }

    /// A turn started while they were going in again: whoever sent it, they are not entered a
    /// second time. They count as handed until the CLI's word says whose turn it is.
    fn take_back_resubmission(&mut self) {
        // What the box holds of them by now goes, so that the next Enter does not send it.
        let Some(outgoing) = self.take_out_of_box() else {
            return;
        };
        let is_person = outgoing.entries.iter().any(|entry| entry.is_person);
        self.reach.handed.push(Handed {
            entries: outgoing.entries,
            text: outgoing.text,
            is_person,
            at: self.now,
            steps: self.reach.steps,
            calls: Vec::new(),
            row: self.reach.row_before.take(),
            heard: self.reach.heard_before,
            is_pressed: true,
            is_interrupted: true,
            proof: Proof::Look,
        });
    }
}
