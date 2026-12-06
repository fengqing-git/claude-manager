//! A switch planned ahead (`docs/crew.md`〈監工對話〉): the conversation's record grew past the
//! size the person is warned at, or its lead's account used 90 % of a usage window while another
//! lead card can take over. The lead is asked once, between turns, for a short handover note; the
//! goal moves once that is written or after a while (`Timing::note`), never during a turn nor
//! while a task of it is merged or closed or the goal lands. With no other lead card the person
//! is told instead, once for each reset of the window.

use cm_chat_proto::{ChatEventBody, ItemBody};
use cm_proto::{
    CrewHandoverNote, CrewHandoverPlan, MAX_CREW_HANDOVER_NOTE_BYTES, TeamHandoverCause,
    TeamQuotaWindow,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::super::pending::Anew;
use super::super::pick::Lead;
use super::super::sending::{NEWS_KEY, Sending, Sent, key};
use super::super::{lock, notes, prompt};
use super::{Follow, Next};
use crate::crew::lead_port::LeadUsage;

/// The share of a usage window past which the goal moves to another lead card ahead.
const PLANNED_AT: u8 = 90;
/// How often another lead card is looked for while none could take over.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub(super) struct Planned {
    why: Why,
    since: Timestamp,
    /// Past it the goal moves without a note.
    due: Instant,
    due_at: Timestamp,
    step: Step,
}

enum Why {
    /// The record grew past the size the person is warned at: a new conversation on the same
    /// lead takes over.
    Large,
    /// Its lead's account has nearly used up `usage`'s window: `to` takes over.
    NearlyFull { usage: LeadUsage, to: Lead },
}

enum Step {
    /// Not asked yet: a turn is on, or something else waits to go in.
    Unasked,
    /// The ask is on its way in.
    Asked,
    /// The ask went in: what the lead says until its turn ends is the note, by item.
    Writing(Vec<(String, String)>),
    /// The lead's turn ended, with what it wrote if anything.
    Written(Option<String>),
}

impl Why {
    fn cause(&self) -> TeamHandoverCause {
        match self {
            Self::Large => TeamHandoverCause::RecordTooLarge,
            Self::NearlyFull { .. } => TeamHandoverCause::NearlyFull,
        }
    }

    /// Why the lead is about to hand over, as it is told.
    fn words(&self) -> String {
        match self {
            Self::Large => "The record of this conversation has grown large, so the goal goes on \
                            in a new conversation of yours shortly."
                .to_owned(),
            Self::NearlyFull { usage, to } => {
                let window = match usage.window {
                    TeamQuotaWindow::FiveHour => "5-hour",
                    TeamQuotaWindow::Weekly => "weekly",
                };
                format!(
                    "Your account has used {}% of its {window} usage, so the lead card {} takes \
                     this goal over shortly.",
                    usage.percent,
                    to.name.replace(['\n', '\r'], " ")
                )
            }
        }
    }
}

impl Planned {
    /// Whether the goal moves as soon as it may.
    fn is_due(&self, now: Instant) -> bool {
        matches!(self.step, Step::Written(_)) || now >= self.due
    }

    /// As the person sees it.
    fn shown(&self) -> CrewHandoverPlan {
        CrewHandoverPlan {
            cause: self.why.cause(),
            since: self.since,
            is_asked: !matches!(self.step, Step::Unasked),
            until: self.due_at,
            to: match &self.why {
                Why::Large => None,
                Why::NearlyFull { to, .. } => Some(to.name.clone()),
            },
        }
    }
}

/// The fullest window `usage` has nearly used up, if any.
fn nearly_full(usage: &[LeadUsage]) -> Option<LeadUsage> {
    usage
        .iter()
        .filter(|used| used.percent >= PLANNED_AT)
        .max_by_key(|used| used.percent)
        .copied()
}

/// What of the lead's words is kept as its note: its turn's replies, in order.
fn note_of(said: &[(String, String)]) -> Option<String> {
    let words: Vec<&str> = said
        .iter()
        .map(|(_, text)| text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    notes::cut(&words.join("\n\n"))
}

impl Follow<'_> {
    /// Plans a switch for `why`, unless one is planned already.
    fn plan(&mut self, why: Why) {
        if self.planned.is_some() {
            return;
        }
        let wait = self.leads.timing().note;
        let since = Timestamp::now();
        let due_at = jiff::SignedDuration::try_from(wait)
            .ok()
            .and_then(|wait| since.checked_add(wait).ok())
            .unwrap_or(since);
        tracing::info!(goal = self.slot.goal, cause = ?why.cause(), "a goal's lead is to hand over ahead; it is asked for a note first");
        self.planned = Some(Planned {
            why,
            since,
            due: Instant::now() + wait,
            due_at,
            step: Step::Unasked,
        });
        self.show_plan();
    }

    fn show_plan(&self) {
        *lock(&self.slot.planned) = self.planned.as_ref().map(Planned::shown);
    }

    /// A plan that no longer holds is dropped.
    pub(super) fn drop_plan(&mut self) {
        if self.planned.take().is_some() {
            self.show_plan();
        }
    }

    /// The record was read at `bytes`: past the size the person is warned at, the goal is to go
    /// on in a new conversation.
    pub(super) fn plan_for_record(&mut self, bytes: u64) {
        if super::super::record::is_large(bytes) {
            self.plan(Why::Large);
        }
    }

    /// As runs are looked over: a switch to plan for the lead's usage, the note to ask for, and
    /// whether the goal moves now.
    pub(super) async fn plan_ahead(&mut self) -> Option<Next> {
        if !self.went_live {
            return None;
        }
        self.plan_for_usage().await;
        self.go_ahead().await
    }

    /// Plans a switch to another lead card when the lead's account has nearly used up a window,
    /// or tells the person that none can take over; a window that reset meanwhile ends the plan.
    async fn plan_for_usage(&mut self) {
        let lead = self.started.lead.clone();
        let leads = self.leads;
        let core = &leads.core;
        let Some(usage) = nearly_full(&core.usage(lead.account, lead.engine)) else {
            self.looked_for_spare = None;
            if matches!(
                self.planned,
                Some(Planned {
                    why: Why::NearlyFull { .. },
                    ..
                })
            ) {
                tracing::info!(
                    goal = self.slot.goal,
                    "a goal's lead has usage again; it stays"
                );
                self.drop_plan();
            }
            return;
        };
        if self.planned.is_some() {
            return;
        }
        let now = Instant::now();
        if self
            .looked_for_spare
            .is_some_and(|at| now.saturating_duration_since(at) < LOOK_AGAIN)
        {
            return;
        }
        self.looked_for_spare = Some(now);
        let Some(daemon) = self.daemon() else {
            return;
        };
        let is_full =
            |other: &Lead| nearly_full(&core.usage(other.account, other.engine)).is_some();
        let spare = leads
            .spare(&daemon, &self.slot, lead.account, is_full)
            .await;
        match spare {
            Some(to) => self.plan(Why::NearlyFull { usage, to }),
            None => leads.tell_alone(&self.slot.goal, lead.account, usage),
        }
    }

    /// Asks for the note once nothing else is under way; moves the goal once that is due.
    pub(super) async fn go_ahead(&mut self) -> Option<Next> {
        let planned = self.planned.as_ref()?;
        let goal = &self.slot.goal;
        // Paused, or stopped by the person, it waits as everything else does.
        let is_held = self.leads.core.is_paused() || self.leads.guard.is_held(goal);
        if self.is_turn_on || is_held {
            return None;
        }
        if planned.is_due(Instant::now()) {
            if self.leads.core.is_merging(goal) {
                return None;
            }
            let planned = self.planned.take()?;
            return Some(self.switch_ahead(planned).await);
        }
        if matches!(planned.step, Step::Unasked) {
            self.ask_for_note().await;
        }
        None
    }

    /// Whether news waits for the switch: the lead is writing its note, or is about to go.
    pub(super) fn is_handing_over(&self) -> bool {
        self.planned.as_ref().is_some_and(|planned| {
            !matches!(planned.step, Step::Unasked) || planned.is_due(Instant::now())
        })
    }

    /// Alone in its turn: nothing of the daemon's or the person's waits to go in with it.
    async fn ask_for_note(&mut self) {
        let Some(daemon) = self.daemon() else {
            return;
        };
        if !self.sent.is_empty() {
            return;
        }
        let waiting = self.started.live.runner.waiting().await;
        if !waiting.is_ok_and(|waiting| waiting.is_empty()) {
            return;
        }
        let Some(planned) = &self.planned else {
            return;
        };
        let text = prompt::inert(&prompt::handover_ask(&planned.why.words()));
        let key = key(NEWS_KEY);
        let taken = daemon
            .chat
            .tell_as_daemon(&self.started.live, key.clone(), text.clone(), Vec::new())
            .await;
        if let Err(error) = taken {
            tracing::warn!(goal = self.slot.goal, code = %error.code, "a goal's conversation did not take the ask for a handover note; it is asked again");
            return;
        }
        tracing::info!(
            goal = self.slot.goal,
            "asked a goal's lead for a handover note"
        );
        if let Some(planned) = &mut self.planned {
            planned.step = Step::Asked;
        }
        self.show_plan();
        self.went_in(Sent::new(key, text, Sending::News(Vec::new())));
    }

    /// A row of the conversation went in: the ask, the lead's note follows.
    pub(super) fn saw_row(&mut self, text: &str) {
        let Some(planned) = &mut self.planned else {
            return;
        };
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if matches!(planned.step, Step::Asked) && words.contains(prompt::NOTE_ASKED) {
            planned.step = Step::Writing(Vec::new());
        }
    }

    /// The lead's words while it writes its note.
    pub(super) fn hear_note(&mut self, body: &ChatEventBody) {
        let Some(Planned {
            step: Step::Writing(said),
            ..
        }) = &mut self.planned
        else {
            return;
        };
        let room = |kept: &str| kept.len() < 2 * MAX_CREW_HANDOVER_NOTE_BYTES;
        match body {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                let ItemBody::Assistant { text, .. } = &item.body else {
                    return;
                };
                match said.iter_mut().find(|(id, _)| *id == item.id) {
                    Some((_, kept)) => kept.clone_from(text),
                    None => said.push((item.id.clone(), text.clone())),
                }
            }
            ChatEventBody::TextAppended { id, text } => {
                if let Some((_, kept)) = said.iter_mut().find(|(kept, _)| kept == id)
                    && room(kept)
                {
                    kept.push_str(text);
                }
            }
            _ => {}
        }
    }

    /// A turn ended: the one the lead wrote its note in, maybe. One that did not end well
    /// leaves no note.
    pub(super) fn note_turn_ended(&mut self, is_done: bool) {
        let Some(planned) = &mut self.planned else {
            return;
        };
        if let Step::Writing(said) = &planned.step {
            let note = if is_done { note_of(said) } else { None };
            planned.step = Step::Written(note);
        }
    }

    /// The goal moves as planned, with the lead's note when it wrote one.
    async fn switch_ahead(&mut self, planned: Planned) -> Next {
        self.show_plan();
        let cause = planned.why.cause();
        let note = match planned.step {
            Step::Written(Some(text)) => Some(CrewHandoverNote {
                text,
                by: self.started.lead.name.clone(),
                at: Timestamp::now(),
                cause,
            }),
            _ => None,
        };
        tracing::info!(
            goal = self.slot.goal,
            ?cause,
            has_note = note.is_some(),
            "a goal's lead hands over as planned"
        );
        if let Some(note) = &note {
            self.leads.keep_note(&self.slot.goal, note.clone()).await;
        }
        let mut handover = self.handover(cause, false);
        handover.note = note;
        match planned.why {
            Why::Large => {
                self.leads
                    .change_pending(&self.slot.goal, |pending| pending.anew = Some(Anew::Large))
                    .await;
            }
            Why::NearlyFull { to, .. } => handover.to = Some(to.card),
        }
        self.hand_over_as(handover).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn used(window: TeamQuotaWindow, percent: u8) -> LeadUsage {
        LeadUsage {
            window,
            percent,
            resets_at: None,
        }
    }

    #[test]
    fn only_a_window_at_ninety_percent_plans_a_switch() {
        assert_eq!(nearly_full(&[used(TeamQuotaWindow::FiveHour, 89)]), None);
        let both = [
            used(TeamQuotaWindow::FiveHour, 91),
            used(TeamQuotaWindow::Weekly, 96),
        ];
        assert_eq!(nearly_full(&both), Some(both[1]));
        assert_eq!(
            nearly_full(&[used(TeamQuotaWindow::Weekly, 90)]),
            Some(used(TeamQuotaWindow::Weekly, 90)),
            "a week at 90 % holds no start yet, but its lead moves ahead"
        );
    }

    #[test]
    fn the_note_is_what_the_lead_replied_in_order() {
        let said = vec![
            ("a1".to_owned(), " Doing the login form.\n".to_owned()),
            ("a2".to_owned(), "  ".to_owned()),
            ("a3".to_owned(), "Next: the tests.".to_owned()),
        ];
        assert_eq!(
            note_of(&said).as_deref(),
            Some("Doing the login form.\n\nNext: the tests.")
        );
        assert_eq!(note_of(&[]), None);
    }
}
