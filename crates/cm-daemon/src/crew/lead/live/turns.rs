//! What is followed of a lead's turns: whether one runs and a card waits in the conversation
//! (the goal says so, and this computer stays awake meanwhile), and what is open, told again
//! once its context was compacted or cleared.

use cm_chat_proto::ConversationState;
use jiff::Timestamp;

use super::super::Leads;
use super::super::prompt;
use super::super::sending::{NEWS_KEY, Sending, Sent, key};
use super::{Follow, is_turn};
use crate::daemon::Daemon;

pub(super) struct Turns<'a> {
    leads: &'a Leads,
    goal: String,
    is_on: bool,
    card_since: Option<Timestamp>,
    pub(super) owes_open_items: bool,
}

impl<'a> Turns<'a> {
    pub(super) fn new(leads: &'a Leads, goal: &str) -> Self {
        Self {
            leads,
            goal: goal.to_owned(),
            is_on: false,
            card_since: None,
            owes_open_items: false,
        }
    }

    pub(super) fn follow(&mut self, state: ConversationState) {
        let is_on = is_turn(state);
        let card_since = match state {
            ConversationState::NeedsApproval
            | ConversationState::NeedsAnswer
            | ConversationState::NeedsPlanReview => {
                self.card_since.or_else(|| Some(Timestamp::now()))
            }
            _ => None,
        };
        if (is_on, card_since) != (self.is_on, self.card_since) {
            self.is_on = is_on;
            self.card_since = card_since;
            self.leads.core.turn_state(&self.goal, is_on, card_since);
        }
    }
}

/// However a run ends, its lead is in no turn after it.
impl Drop for Turns<'_> {
    fn drop(&mut self) {
        if self.is_on || self.card_since.is_some() {
            self.leads.core.turn_state(&self.goal, false, None);
        }
    }
}

impl Follow<'_> {
    /// Gives a lead whose context was compacted or cleared what is open, once it works again or
    /// the person speaks to it.
    pub(super) async fn give_open_items(&mut self, daemon: &Daemon, is_turn_on: bool) {
        if !self.turns.owes_open_items || !(is_turn_on || self.is_person_heard) {
            return;
        }
        let goal = &self.slot.goal;
        let items = self.leads.core.open_items(goal).await;
        if items.is_empty() {
            self.turns.owes_open_items = false;
            return;
        }
        let key = key(NEWS_KEY);
        let text = prompt::inert(&format!(
            "[Claude Manager] Your context was compacted or cleared. What is open in this goal \
             now:\n{items}"
        ));
        let taken = daemon
            .chat
            .tell_as_daemon(&self.started.live, key.clone(), text.clone(), Vec::new())
            .await;
        match taken {
            Ok(_) => {
                self.turns.owes_open_items = false;
                self.went_in(Sent::new(key, text, Sending::News(Vec::new())));
            }
            Err(error) => {
                tracing::warn!(goal, code = %error.code, "a goal's conversation did not take its open items; they wait");
            }
        }
    }
}
