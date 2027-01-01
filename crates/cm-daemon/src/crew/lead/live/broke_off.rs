//! What went into a goal's conversation whose program then broke off, looked at once that is
//! back. Claude Code begun again has only what the engine gives it once more. Codex's server goes
//! on without its program, and has what the model read on record under its key. What was lost goes
//! in again: the word to go on with a turn cut short before any news, the person's from where it
//! is kept. News waits with the daemon as long as the program is away, also what the conversation
//! still held: by itself it would begin a turn as that is back, and nobody would go on with the
//! one cut short. Once it is away for more than a moment the goal says so.

use cm_chat::conversation::WaitingMessage;
use cm_model::Provider;
use cm_proto::CrewGoalDelayReason;
use tokio::time::Instant;

use super::super::sending::Sent;
use super::Follow;

/// What became of something that went in before its program broke off.
enum Found {
    /// The conversation has it, as what goes in now.
    Here,
    /// The model read it, in a turn that may be over by now.
    Read,
    /// The turn under way may have yet to read it: its end says so at the latest.
    Open,
    Lost,
}

impl Follow<'_> {
    pub(super) fn doubt_sent(&mut self) {
        for sent in &mut self.sent {
            sent.is_in_doubt = true;
        }
    }

    /// Whether its program broke off, and it is not back or was not looked at since.
    pub(super) fn is_away(&self) -> bool {
        self.away_since.is_some() || !self.started.live.runner.status().borrow().is_linked
    }

    /// From when on the goal says that its program is away and begun again by itself, as one that
    /// starts does: as long as somebody may wait for it, which the person's stop ends, and closing
    /// the goal.
    fn says_away_at(&self) -> Option<Instant> {
        let is_waited_for = !self.close_after_turn && !self.leads.guard.is_held(&self.slot.goal);
        let since = self.away_since.filter(|_| is_waited_for)?;
        Some(since + self.leads.timing().away)
    }

    /// When it begins to say so, unless it does already.
    pub(super) fn away_due(&self) -> Option<Instant> {
        self.says_away_at()
            .filter(|_| self.delay != Some(CrewGoalDelayReason::Claude))
    }

    pub(super) async fn tell_away(&mut self) {
        let is_away = self.says_away_at().is_some_and(|at| at <= Instant::now());
        let is_said = self.went_live && self.delay == Some(CrewGoalDelayReason::Claude);
        if is_away != is_said {
            let reason = is_away.then_some(CrewGoalDelayReason::Claude);
            self.tell_delay(reason).await;
        }
    }

    /// Its program is back: what went with the one before goes in again now, and so does the news
    /// that waited for it.
    pub(super) async fn tell_lost_again(&mut self) {
        self.away_since = None;
        self.awaits_turn = false;
        let is_lost = self.settle_sent().await;
        self.again.go_first(is_lost);
        self.deliver().await;
    }

    /// Of what is in doubt, what the model read, and whether any of it was lost. What was is let
    /// go of, so it goes in again as what waits does.
    pub(super) async fn settle_doubts(&mut self, waiting: &[WaitingMessage]) -> (Vec<Sent>, bool) {
        let (mut read, mut is_lost) = (Vec::new(), false);
        // The turn that ended with its program is seen to first.
        if self.away_since.is_some() {
            return (read, is_lost);
        }
        for mut sent in std::mem::take(&mut self.sent) {
            let found = if sent.is_in_doubt {
                self.find(&sent, waiting).await
            } else {
                Found::Here
            };
            match found {
                Found::Here => {
                    sent.is_in_doubt = false;
                    self.sent.push(sent);
                }
                Found::Read => read.push(sent),
                Found::Open => self.sent.push(sent),
                Found::Lost => is_lost = true,
            }
        }
        if is_lost {
            tracing::warn!(
                goal = self.slot.goal,
                "what a goal's conversation was just given went with its program; it goes in again"
            );
        }
        (read, is_lost)
    }

    async fn find(&self, sent: &Sent, waiting: &[WaitingMessage]) -> Found {
        if waiting.iter().any(|message| message.key == sent.key) {
            return Found::Here;
        }
        let runner = &self.started.live.runner;
        let Ok(is_known) = runner.knows_send(sent.key.clone()).await else {
            return Found::Open;
        };
        // Read after that: it may just have broken off once more.
        if !runner.status().borrow().is_linked {
            return Found::Open;
        }
        match (self.started.lead.provider, is_known) {
            (Provider::Claude, true) => Found::Here,
            (Provider::Claude, false) => Found::Lost,
            (Provider::Codex, true) => Found::Read,
            (Provider::Codex, false) if self.has_turn() => Found::Open,
            (Provider::Codex, false) => Found::Lost,
            // Its turn ended with its program: no server goes on with it.
            (Provider::Antigravity, true) => Found::Read,
            (Provider::Antigravity, false) => Found::Lost,
        }
    }
}
