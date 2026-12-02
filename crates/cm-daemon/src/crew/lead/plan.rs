//! How a lead's Claude Code comes to a goal's conversation, and what goes in first:
//!
//! - A goal that never ran starts a new conversation under an id the daemon made, with the
//!   person's first message.
//! - Otherwise the same session goes on (`--resume`) when the lead stays, or when both the
//!   lead before and this one sync their conversations (one library, `docs/conversation-sync.md`)
//!   and its record is in that library on this computer; a turn the change cut short goes on
//!   with `[Lead handed over …] Continue where you left off.`
//! - Without that, the new lead starts a new conversation from a brief (`contextLost`).
//!
//! The note of the conversion from the old 協作 goes along in the instructions until a turn read
//! it. Taking a goal up begins no turn by itself unless one was cut short: the person's words, or
//! news, do.

use super::pending::{Handover, Pending, Queued};
use super::pick::Lead;
use super::{Leads, account, prompt};
use crate::chat::runners::LaunchStart;
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

pub(super) struct Plan {
    pub(super) start: LaunchStart,
    /// The person's first message, while it waits.
    pub(super) first: Option<String>,
    /// What goes in after it.
    pub(super) pending: Pending,
    pub(super) is_context_lost: bool,
    /// How many of the person's messages waited as it was made.
    pub(super) said: usize,
}

impl Plan {
    fn new(start: LaunchStart, pending: Pending) -> Self {
        Self {
            said: pending.queued.len(),
            start,
            first: None,
            pending,
            is_context_lost: false,
        }
    }
}

fn new_session() -> String {
    uuid::Uuid::new_v4().hyphenated().to_string()
}

impl Leads {
    pub(super) async fn plan(
        &self,
        daemon: &Daemon,
        goal: &LeadGoal,
        lead: &Lead,
        handover: Option<&Handover>,
    ) -> Plan {
        // Kept at once: the core tells it only here.
        if let Some(note) = self.core.take_conversion_note(&goal.id) {
            let note = prompt::inert(&note);
            self.change_pending(&goal.id, move |pending| pending.note = Some(note))
                .await;
        }
        let (first, mut pending) = self.kept(&goal.id).await;
        let said = pending.queued.len();
        if let Some(text) = first {
            // Its first message never went in: it starts as new, under the id it was given if
            // it has one, which the bridge finds and takes up should Claude Code have written it.
            let session = goal.session.clone().unwrap_or_else(new_session);
            return Plan {
                first: Some(text),
                ..Plan::new(LaunchStart::New { session }, pending)
            };
        }
        let Some(session) = goal.session.clone() else {
            let session = new_session();
            return Plan::new(LaunchStart::New { session }, pending);
        };
        let from = handover.and_then(|handover| handover.from.as_ref());
        let cause = handover.and_then(|handover| handover.cause);
        let brief = || {
            let from = from.filter(|from| from.account != lead.account);
            prompt::brief(&goal.title, from.map(|from| from.card.as_str()), cause)
        };
        if pending.is_fresh && pending.line.is_some() {
            // The brief a new conversation was to start from never went in, so nothing of it was
            // written: it starts again under the same id, as things stand now.
            let is_quiet = pending.is_quiet;
            pending.begin_with(brief(), true, is_quiet);
            return Plan::new(LaunchStart::New { session }, pending);
        }
        if account::can_take_up(daemon, &session, goal.lead, lead.account).await {
            if handover.is_some_and(|handover| handover.is_interrupted) {
                let line = match from {
                    Some(from) if from.account == lead.account => {
                        prompt::taken_up_again(&lead.name, cause)
                    }
                    Some(from) => prompt::handed_over(&from.card, &lead.name, cause),
                    None => prompt::handed_over("the lead before", &lead.name, cause),
                };
                pending.begin_with(line, false, false);
            }
            return Plan::new(LaunchStart::Resume { session }, pending);
        }
        tracing::info!(goal = goal.id, instance = %lead.account, "a goal's conversation can't come along to its new lead; it starts over from a brief");
        let is_cut_short = handover.is_some_and(|handover| handover.is_interrupted);
        pending.begin_with(brief(), true, !is_cut_short);
        if let Some(handover) = handover {
            pending.carry_first(handover.unanswered.iter().cloned().map(Queued::of));
        }
        Plan {
            is_context_lost: true,
            said,
            ..Plan::new(
                LaunchStart::New {
                    session: new_session(),
                },
                pending,
            )
        }
    }
}
