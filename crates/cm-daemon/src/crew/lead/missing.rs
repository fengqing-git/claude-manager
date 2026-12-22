//! Whether the record of a goal's conversation is there, before a lead takes it up again
//! (`chat::sight`). Claude Code does not go on with a conversation it finds no record of: it says
//! so and ends, however often it is started. That is the conversation's own trouble, never its
//! lead's account's, on which other goals run.
//!
//! - Gone for certain, a new conversation on the same lead goes on with the goal, once: when that
//!   one cannot get going either, the goal waits as after any other failed start.
//! - One nothing was ever said in, which Claude Code itself moved on to (its list of sessions),
//!   takes nobody's place: the one it moved on from, which has a record, goes on.
//! - While the account's conversations are not all in place nothing is certain: its Linux has not
//!   mounted them yet and may have an old copy, or still moves its own to this computer, as that
//!   of the account that ran the goal last may. The goal waits until they are, and never starts
//!   anew by itself.
//! - Where this computer cannot tell, the conversation is taken up as ever and Claude Code's own
//!   words decide.

use cm_model::InstanceId;
use cm_proto::{CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting};

use super::pending::Handover;
use super::pick::{Lead, named};
use super::start::{TakeUp, lead_name};
use super::{Leads, Slot, account, lock};
use crate::chat::{self, Sight, record_size};
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

/// How often in a row Claude Code may not find a record that is there: it may have come into
/// place just then.
const TRIES: u32 = 2;
/// How many of a goal's conversations are looked through for the last one with a record.
const LOOK_BACK: usize = 16;

/// What a goal's take-ups met of its conversation's record.
#[derive(Debug, Default)]
pub(super) struct Met {
    /// The conversation Claude Code said it finds no record of, and how often in a row.
    not_found: Option<(String, u32)>,
    /// The earlier conversation the goal went back to, once.
    back_to: Option<String>,
    waits: Option<Awaited>,
}

/// The account whose record the goal waits for, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Awaited {
    account: InstanceId,
    name: String,
    why: CrewGoalWaitWhy,
}

impl Slot {
    /// Claude Code found no record of `session`.
    pub(super) fn found_no_record(&self, session: &str) {
        let mut met = lock(&self.record);
        met.not_found = match met.not_found.take() {
            Some((known, times)) if known == session => Some((known, times.saturating_add(1))),
            _ => Some((session.to_owned(), 1)),
        };
    }

    /// Its conversation got going, or the person has it tried again: what was met is over.
    pub(super) fn forget_record(&self) {
        *lock(&self.record) = Met::default();
    }

    fn refusals(&self, session: &str) -> u32 {
        lock(&self.record)
            .not_found
            .as_ref()
            .filter(|(known, _)| known == session)
            .map_or(0, |(_, times)| *times)
    }
}

/// What a take-up does about the record of the goal's conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Record {
    /// The conversation goes on, or comes along or not, as ever.
    AsIs,
    /// This one, which the goal ran before, goes on in its place.
    Back(String),
    /// A new one goes on.
    Missing,
    /// The goal waits for it.
    Wait(Awaited),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Takes,
    Leaves,
    Waits(CrewGoalWaitWhy),
}

/// For the lead that ran the conversation last, whose Claude Code said `refusals` times in a row
/// that it finds no record.
fn verdict(sight: Sight, refusals: u32) -> Verdict {
    match sight {
        Sight::Gone => Verdict::Leaves,
        Sight::There if refusals < TRIES => Verdict::Takes,
        Sight::There => Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
        Sight::NotYet => Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted),
        Sight::InLinux | Sight::Unknown if refusals == 0 => Verdict::Takes,
        // Its Claude Code looked through all the account has.
        Sight::InLinux => Verdict::Leaves,
        Sight::Unknown => Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted),
    }
}

/// For another lead, which takes the conversation along only from the one library: where it
/// cannot, a new one starts from a brief as ever (`plan`).
fn verdict_elsewhere(sight: Sight) -> Verdict {
    match sight {
        Sight::Gone => Verdict::Leaves,
        Sight::NotYet => Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted),
        Sight::There | Sight::InLinux | Sight::Unknown => Verdict::Takes,
    }
}

impl Leads {
    /// What becomes of `goal`'s conversation as `lead` is about to take it up.
    pub(super) async fn look_for_record(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        goal: &LeadGoal,
        lead: &Lead,
    ) -> Record {
        let Some(session) = goal.session.as_deref() else {
            return Record::AsIs;
        };
        // One that starts as new, also when it was tried before, needs none.
        let (first, pending) = self.kept(&goal.id).await;
        let is_new = pending.is_fresh && pending.line.is_some();
        if first.is_some() || pending.anew.is_some() || is_new {
            return Record::AsIs;
        }
        // An account stopped meanwhile is not started for this: the goal goes on once it runs
        // again, or the person opens it.
        let last = goal.lead.filter(|last| *last != lead.account);
        let waited = lock(&slot.record).waits.take();
        if let Some(waited) = waited
            && (waited.account == lead.account || last == Some(waited.account))
            && account::is_stopping(daemon, waited.account)
        {
            return Record::Wait(waited);
        }
        let is_same = goal.lead == Some(lead.account);
        if !is_same && !account::are_synced(daemon, goal.lead, lead.account).await {
            return Record::AsIs;
        }
        // The account that ran it last may still move it to where this one reads it.
        if let Some(last) = last
            && chat::are_moving(daemon, last)
        {
            let cards = self.core.leads(&goal.project);
            return Record::Wait(Awaited {
                account: last,
                name: lead_name(daemon, &cards, last).await.name,
                why: CrewGoalWaitWhy::RecordsNotMounted,
            });
        }
        let sight = chat::sight(daemon, lead.account, session).await;
        let refusals = slot.refusals(session);
        let verdict = if is_same {
            verdict(sight, refusals)
        } else {
            verdict_elsewhere(sight)
        };
        match verdict {
            Verdict::Takes => Record::AsIs,
            Verdict::Waits(why) => Record::Wait(Awaited {
                account: lead.account,
                name: lead.account_name.clone(),
                why,
            }),
            Verdict::Leaves => {
                let before = self.way_back(daemon, slot, lead, session).await;
                tracing::warn!(goal = goal.id, instance = %lead.account, ?sight, refusals, goes_back = before.is_some(), "the record of a goal's conversation is gone");
                match before {
                    Some(before) => Record::Back(before),
                    None if is_same => Record::Missing,
                    None => Record::AsIs,
                }
            }
        }
    }

    /// The conversation to go on with in place of `session`: gone back to once, so that two that
    /// Claude Code finds neither of never take turns.
    async fn way_back(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        lead: &Lead,
        session: &str,
    ) -> Option<String> {
        let known = lock(&slot.record).back_to.clone();
        if let Some(known) = known {
            // Else its lead could not start it: it was not tried yet.
            return (known != session).then_some(known);
        }
        let before = self
            .moved_on_from(daemon, &slot.goal, lead, session)
            .await?;
        lock(&slot.record).back_to = Some(before.clone());
        Some(before)
    }

    /// The conversation Claude Code moved on from by itself to `session`, which nothing was said
    /// in: the last one of `goal`'s before it with a record, when that ends with Claude Code going
    /// on elsewhere. One the person cleared or left ends otherwise, and stays left.
    async fn moved_on_from(
        &self,
        daemon: &Daemon,
        goal: &str,
        lead: &Lead,
        session: &str,
    ) -> Option<String> {
        for before in self.owned.before(goal, session).into_iter().take(LOOK_BACK) {
            if let Some(is_left) = record_size::is_moved_on(daemon, lead.account, &before).await {
                return is_left.then_some(before);
            }
        }
        None
    }

    /// The goal waits for the record of its conversation; looked for again whenever an account
    /// changes, and from time to time.
    pub(super) async fn wait_for_record(
        &self,
        slot: &Slot,
        handover: Option<&Handover>,
        awaited: Awaited,
    ) -> TakeUp {
        let Awaited { account, name, why } = awaited.clone();
        lock(&slot.record).waits = Some(awaited);
        let detail = if why == CrewGoalWaitWhy::RecordNotFound {
            format!(
                "{name}'s Claude Code does not find the record of the goal's conversation, which \
                 is there; try again, or go on in a new conversation"
            )
        } else {
            format!(
                "{name}'s conversations are not all in place yet; the goal goes on by itself once \
                 they are"
            )
        };
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::ClaudeNotReady,
            worker: Some(named(account, name)),
            until: None,
            detail: Some(detail),
            why: Some(why),
            short: None,
            wider: None,
        };
        self.wait_for_lead(slot, handover, waiting).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOT_MOUNTED: Verdict = Verdict::Waits(CrewGoalWaitWhy::RecordsNotMounted);

    #[test]
    fn only_a_record_gone_for_certain_is_left() {
        for (sight, verdicts) in [
            (Sight::Gone, [Verdict::Leaves; 3]),
            (
                Sight::There,
                [
                    Verdict::Takes,
                    Verdict::Takes,
                    Verdict::Waits(CrewGoalWaitWhy::RecordNotFound),
                ],
            ),
            // Only in its Linux: Claude Code's own words are all there is.
            (
                Sight::InLinux,
                [Verdict::Takes, Verdict::Leaves, Verdict::Leaves],
            ),
            (Sight::NotYet, [NOT_MOUNTED; 3]),
            (Sight::Unknown, [Verdict::Takes, NOT_MOUNTED, NOT_MOUNTED]),
        ] {
            for (refusals, expected) in (0..).zip(verdicts) {
                assert_eq!(verdict(sight, refusals), expected, "{sight:?} {refusals}");
            }
        }
    }

    #[test]
    fn another_lead_waits_for_what_is_not_there_yet() {
        assert_eq!(verdict_elsewhere(Sight::NotYet), NOT_MOUNTED);
        assert_eq!(verdict_elsewhere(Sight::Gone), Verdict::Leaves);
        for sight in [Sight::There, Sight::InLinux, Sight::Unknown] {
            assert_eq!(verdict_elsewhere(sight), Verdict::Takes, "{sight:?}");
        }
    }
}
