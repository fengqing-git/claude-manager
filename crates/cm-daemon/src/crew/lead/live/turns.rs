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
    /// When Claude last began to put something out.
    answered_at: Option<Timestamp>,
}

impl<'a> Turns<'a> {
    pub(super) fn new(leads: &'a Leads, goal: &str) -> Self {
        Self {
            leads,
            goal: goal.to_owned(),
            is_on: false,
            card_since: None,
            owes_open_items: false,
            answered_at: None,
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
            let was_on = std::mem::replace(&mut self.is_on, is_on);
            self.card_since = card_since;
            self.leads.core.turn_state(&self.goal, is_on, card_since);
            if was_on && !is_on {
                self.leads.wake_line();
            }
        }
    }

    /// Claude put something out. Whether what is open is still to be told.
    pub(super) fn answers(&mut self, at: Timestamp) -> bool {
        self.answered_at = Some(at);
        self.owes_open_items
    }
}

/// However a run ends, its lead is in no turn after it.
impl Drop for Turns<'_> {
    fn drop(&mut self) {
        if self.is_on || self.card_since.is_some() {
            self.leads.core.turn_state(&self.goal, false, None);
            self.leads.wake_line();
        }
    }
}

impl Follow<'_> {
    /// Whether Claude put something out in the turn under way. By the time, as the turn's start
    /// and what came in it are heard of in either order.
    fn is_answering(&self) -> bool {
        let status = self.started.live.runner.status();
        let began = status.borrow().status.turn_started_at;
        began.is_some_and(|began| self.turns.answered_at >= Some(began))
    }

    /// Gives a lead whose context was compacted or cleared what is open, once Claude answers
    /// again: right behind the words that began the turn, it would have Claude Code cut the turn
    /// short and begin another.
    pub(super) async fn give_open_items(&mut self, daemon: &Daemon, is_turn_on: bool) {
        if !self.turns.owes_open_items || !is_turn_on || !self.is_answering() {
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
