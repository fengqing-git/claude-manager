//! A turn that failed on something that passes by itself, such as a service that holds requests
//! back for a moment, leaves a goal with nobody at work: the same lead is told to go on a little
//! later, a few times in a row, as a worker's task is (`crew::run`). What gets the conversation
//! going meanwhile, or the person's stop, comes before that.

use cm_chat_proto::TurnEndReason;
use tokio::time::Instant;

use super::super::prompt;
use super::super::sending::{NEWS_KEY, Sending, Sent, key};
use super::Follow;
use crate::crew::engine;

#[derive(Default)]
pub(super) struct Again {
    /// Turns that failed so, one after another.
    failed: usize,
    /// When the lead is told to go on.
    pub(super) at: Option<Instant>,
    /// The person's words were in one of them: the turn that ends well in the end answers them.
    pub(super) owes_answer: bool,
}

impl Follow<'_> {
    /// A turn ended, on `error` when it failed; `was_heard`: the person waits for its answer.
    pub(super) fn plan_to_go_on(
        &mut self,
        reason: TurnEndReason,
        error: Option<&str>,
        was_heard: bool,
    ) {
        let passes = reason == TurnEndReason::Error && error.is_some_and(engine::passes);
        if !passes {
            self.again = Again::default();
            return;
        }
        let wait = self.leads.timing().again.get(self.again.failed).copied();
        self.again = Again {
            failed: self.again.failed + 1,
            at: wait.map(|wait| Instant::now() + wait),
            owes_answer: was_heard,
        };
    }

    /// The lead is told to go on, unless something else is about to have it do so.
    pub(super) async fn go_on(&mut self) {
        // As its news does, it waits until the person lets the work go on.
        if self.leads.core.is_paused() {
            self.again.at = Some(Instant::now() + self.leads.timing().tick);
            return;
        }
        self.again.at = None;
        let goal = &self.slot.goal;
        let is_stopped = self.is_cleared || self.leads.guard.is_held(goal);
        let is_leaving = self.leave_after_turn.is_some() || self.anew_after_turn.is_some();
        if self.is_turn_on || is_stopped || is_leaving || self.is_handing_over() {
            return;
        }
        let waiting = self.started.live.runner.waiting().await;
        if !waiting.is_ok_and(|waiting| waiting.is_empty()) {
            return;
        }
        let Some(daemon) = self.daemon() else {
            return;
        };
        let key = key(NEWS_KEY);
        let text = prompt::cut_short(&self.started.lead.name);
        let taken = daemon
            .chat
            .tell_as_daemon(&self.started.live, key.clone(), text.clone(), Vec::new())
            .await;
        if let Err(error) = taken {
            tracing::warn!(goal = self.slot.goal, code = %error.code, "a goal's conversation could not be told to go on after a failed turn");
            return;
        }
        tracing::info!(
            goal = self.slot.goal,
            failed = self.again.failed,
            "a goal's lead goes on after a turn that failed on something that passes"
        );
        self.went_in(Sent::new(key, text, Sending::News(Vec::new())));
    }
}
