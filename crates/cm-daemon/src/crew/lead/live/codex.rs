//! How a run ends where the lead is an account's Codex: judged as a member's is
//! (`engine::account::codex`). One of an account's Antigravity ends the same way
//! ([`super::antigravity`]).

use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, CrewProblem, TeamHandoverCause};
use jiff::Timestamp;

use super::super::limits::{self, Trouble};
use super::{Follow, Next};
use crate::chat::handle::ClaudeStuck;
use crate::chat::runners::RunnerStatus;
use crate::codex::CodexAccounts;
use crate::crew::engine::{End, account_codex};
use crate::daemon::Daemon;
use crate::mcp::session::is_tools_late;

/// A conversation that ended without the daemon ending it, as it stood then.
pub(super) struct Ended {
    pub(super) account: InstanceId,
    pub(super) conversation: RunnerStatus,
    pub(super) failure: Option<ApiError>,
    pub(super) went_live: bool,
}

impl Follow<'_> {
    /// The conversation ended without the daemon ending it: its account's Codex did not open it,
    /// or cannot be reached any more. As with Claude Code, only a limit, a sign-in that ended or a
    /// conversation that never got going moves the goal on; else it waits idle on this lead.
    pub(super) async fn codex_ended(&mut self) -> Next {
        self.ended_as(|daemon, ended| {
            let codex = daemon.codex.status(ended.account);
            let failure = ended.failure;
            account_codex::of_ended(
                &ended.conversation,
                failure,
                codex.as_ref(),
                ended.went_live,
            )
        })
        .await
    }

    /// The same, `judge` saying what its end means.
    pub(super) async fn ended_as(&mut self, judge: impl FnOnce(&Daemon, Ended) -> End) -> Next {
        let was_on = self.is_turn_on;
        let account = self.started.lead.account;
        let Some(daemon) = self.daemon() else {
            return Next::End;
        };
        let conversation = self.started.live.runner.status().borrow().clone();
        let failure = self.started.live.host.bridge_failure();
        // No other lead would have them sooner.
        if failure.as_ref().is_some_and(is_tools_late) && !self.is_stopping(&daemon) {
            return self.not_ready(ClaudeStuck::NoTools).await;
        }
        self.carry_waiting().await;
        self.end().await;
        if self.is_stopping(&daemon) {
            return self.ended_with_account();
        }
        let provider = self.started.lead.provider;
        let ended = Ended {
            account,
            conversation,
            failure,
            went_live: self.went_live,
        };
        let end = judge(&daemon, ended);
        let goal = &self.slot.goal;
        let (problem, detail) = match end {
            End::Limit { until, .. } => {
                let trouble = Trouble::Limit(TeamHandoverCause::UsageLimit);
                return self.leave_for(trouble, until, was_on).await;
            }
            End::Unavailable { problem, .. } if provider == Provider::Antigravity => {
                let trouble = limits::turned_down(problem, self.has_agy_key());
                return self.leave_for(trouble, None, was_on).await;
            }
            End::Unavailable {
                problem: CrewProblem::SignedOut,
                ..
            } => return self.leave_for(Trouble::SignedOut, None, was_on).await,
            End::ChatsFull => return self.waits_for_place(),
            // Its own trouble, not its lead's: `missing` has a new one go on.
            End::ConversationGone { .. } if self.started.is_resumed => {
                tracing::warn!(goal, instance = %account, ?provider, "a lead's program found no record of a goal's conversation");
                self.slot.found_no_record(&self.chat.session);
                return Next::Again(self.started.handover.take());
            }
            End::Unavailable { problem, detail } => (Some(problem), detail),
            End::CannotStart { detail }
            | End::ConversationGone { detail }
            | End::Refused { detail }
            | End::Transient { detail }
            | End::Anew { detail }
            | End::Exited { detail }
                if !self.went_live =>
            {
                (None, detail)
            }
            _ => {
                if was_on {
                    tracing::warn!(goal, instance = %account, "a goal's conversation ended during a turn; it waits on its lead");
                }
                return Next::Idle;
            }
        };
        if problem.is_some() {
            let worker = self.started.lead.worker();
            let choice = self.started.lead.choice();
            self.leads.core.observed(&worker, choice, None, problem);
        }
        let book = &self.leads.book;
        match provider {
            Provider::Antigravity => book.failed(self.key(), detail),
            Provider::Claude | Provider::Codex => {
                book.unavailable(self.key(), Some(detail), Timestamp::now());
            }
        }
        tracing::warn!(goal, instance = %account, ?provider, went_live = self.went_live, "a goal's conversation cannot go on with its lead's program");
        self.leave(TeamHandoverCause::Unavailable, was_on).await
    }

    /// Its lead is passed over for `trouble`, and the next one takes the goal.
    async fn leave_for(&self, trouble: Trouble, until: Option<Timestamp>, was_on: bool) -> Next {
        self.pass_over(trouble, until);
        self.leave(trouble.cause(), was_on).await
    }

    /// The run is over already: the next lead takes the goal.
    async fn leave(&self, cause: TeamHandoverCause, was_on: bool) -> Next {
        let handover = self.handover(cause, was_on);
        self.keep_note(&handover).await;
        Next::Switch(handover)
    }
}
