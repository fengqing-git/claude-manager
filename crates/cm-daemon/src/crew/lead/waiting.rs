//! A goal that waits for a lead, and what it says meanwhile: why, whom it waits for and until
//! when, as far as that is known.

use cm_proto::{
    CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, CrewWaitingMessage,
    MAX_CREW_WAITING_CHARS,
};
use jiff::Timestamp;

use super::files;
use super::pending::{self, Handover, Pictures, Queued, Stood, What};
use super::pick::Lead;
use super::prompt::HANDOVER;
use super::run::not_running;
use super::start::TakeUp;
use super::{Leads, Slot, lock};
use crate::chat::handle::ClaudeStuck;
use crate::crew::lead_port::LeadUpdate;

/// The goal's first message, among those that wait.
pub(super) const FIRST: &str = "first";

fn shown(key: &str, text: &str, pictures: &Pictures, at: Timestamp) -> CrewWaitingMessage {
    CrewWaitingMessage {
        key: key.to_owned(),
        text: text.chars().take(MAX_CREW_WAITING_CHARS).collect(),
        images: u32::try_from(pictures.ids.len()).unwrap_or(u32::MAX),
        at,
    }
}

impl Leads {
    /// The goal says what the person said to it that is in no conversation yet; `going` is on
    /// its way into one.
    pub(super) async fn tell_waiting(&self, goal: &str, going: &[&What]) {
        let (folder, id) = (self.folder.clone(), goal.to_owned());
        let Ok((first, kept)) = tokio::task::spawn_blocking(move || {
            (files::first_at(&folder, &id), pending::read(&folder, &id))
        })
        .await
        else {
            return;
        };
        // A brief another goal's lead wrote is not the person's.
        let first = first
            .filter(|(text, _)| !going.contains(&&What::First) && !text.starts_with(HANDOVER))
            .map(|(text, at)| shown(FIRST, &text, &kept.first, at));
        let is_going = |key: &str| {
            let is_it = |what: &&&What| matches!(what, What::Said(going) if going == key);
            going.iter().any(|what| is_it(&what))
        };
        let rest = kept.queued.iter().filter(|queued| !is_going(&queued.key));
        let rest = rest.map(|queued| {
            let Queued {
                key,
                text,
                pictures,
                at,
            } = queued;
            shown(key, text, pictures, *at)
        });
        let waiting: Vec<CrewWaitingMessage> = first.into_iter().chain(rest).collect();
        {
            let mut told = lock(&self.told_waiting);
            let before = told.get(goal);
            if before.map_or(waiting.is_empty(), |before| *before == waiting) {
                return;
            }
            told.insert(goal.to_owned(), waiting.clone());
        }
        let update = LeadUpdate {
            waiting_messages: Some(waiting),
            ..LeadUpdate::default()
        };
        self.update(goal, update).await;
    }

    /// The goal waits as `waiting` says; told only when that changed.
    pub(super) async fn wait_for_lead(
        &self,
        slot: &Slot,
        handover: Option<&Handover>,
        waiting: CrewGoalWaiting,
    ) -> TakeUp {
        let until = waiting.until;
        slot.set_running(None);
        {
            let mut told = lock(&slot.waiting);
            if told.as_ref() == Some(&waiting) {
                return TakeUp::Waiting(until);
            }
            *told = Some(waiting.clone());
        }
        tracing::info!(goal = slot.goal, reason = ?waiting.reason, "a goal waits for a lead");
        self.keep_stood(&slot.goal, Stood::Waiting, handover.cloned())
            .await;
        self.tell_waiting(&slot.goal, &[]).await;
        let update = LeadUpdate {
            state: Some(CrewGoalState::Waiting),
            waiting: Some(Some(waiting)),
            ..not_running()
        };
        self.update(&slot.goal, update).await;
        TakeUp::Waiting(until)
    }

    /// The goal waits after `lead`'s Claude Code could not get going (`stuck`), until someone
    /// opens it again.
    pub(super) async fn wait_not_ready(&self, slot: &Slot, lead: &Lead, stuck: ClaudeStuck) {
        let (why, detail) = match stuck {
            ClaudeStuck::TrustPrompt => (
                CrewGoalWaitWhy::TrustPrompt,
                format!(
                    "{}'s Claude Code asks whether to trust the goal's folder in a way Claude \
                 Manager could not answer; open the goal to try again",
                    lead.account_name
                ),
            ),
            ClaudeStuck::CodeMode => (
                CrewGoalWaitWhy::CodeMode,
                format!(
                    "{}'s Claude Code asks whether to turn on Code Mode; answer it once in a \
                 conversation of that account, then open the goal",
                    lead.account_name
                ),
            ),
            ClaudeStuck::NotReady => (
                CrewGoalWaitWhy::TimedOut,
                format!(
                    "{}'s Claude Code did not get ready within {} seconds of starting; open the \
                 goal to try again",
                    lead.account_name,
                    self.timing().ready.as_secs()
                ),
            ),
        };
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::ClaudeNotReady,
            worker: Some(lead.named()),
            until: None,
            detail: Some(detail),
            why: Some(why),
            short: None,
            wider: None,
        };
        self.wait_for_lead(slot, None, waiting).await;
    }

    /// All 協作 work is paused: no lead takes the goal up.
    pub(super) async fn wait_paused(&self, slot: &Slot, handover: Option<&Handover>) -> TakeUp {
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::Paused,
            worker: None,
            until: None,
            detail: None,
            why: None,
            short: None,
            wider: None,
        };
        // A pause ends when the person says so: nothing to look at before.
        self.wait_for_lead(slot, handover, waiting).await;
        TakeUp::Waiting(None::<Timestamp>)
    }
}
