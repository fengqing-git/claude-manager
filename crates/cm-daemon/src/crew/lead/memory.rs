//! Memory for a lead's Linux, by the tasks' own rules (`schedule::memory`). What nobody waits for
//! at the screen (news, a goal that waited as the daemon started) starts one Linux after another;
//! the person's own message or opening goes ahead, and waits, saying so, only when there is no
//! memory.

use std::time::Duration;

use cm_proto::{CrewGoalWaitReason, CrewGoalWaiting, CrewShortage};
use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

use super::pending::Handover;
use super::pick::Lead;
use super::start::TakeUp;
use super::{Leads, Slot, account};
use crate::daemon::Daemon;

/// How often a goal that waits for memory asks again; the person's own sooner.
const AGAIN: Duration = Duration::from_secs(15);
const PERSONS_AGAIN: Duration = Duration::from_secs(3);

impl Leads {
    /// `None` when `lead` may start; else what is short, and when to ask again.
    pub(super) async fn waits_for_memory(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        lead: &Lead,
        handover: Option<&Handover>,
    ) -> Option<(CrewShortage, Duration)> {
        let is_person =
            slot.is_persons() || handover.is_some_and(|handover| !handover.unanswered.is_empty());
        let is_up = account::is_up_soon(daemon, lead.account);
        // One at a time: each sees what the one before took.
        let mut booted = self.booted.lock().await;
        let now = Instant::now();
        if !is_up && !is_person {
            let next = booted.map(|at| at + self.timing().between_boots);
            if let Some(next) = next.filter(|next| *next > now) {
                return Some((CrewShortage::Computer, next - now));
            }
        }
        let short = self
            .core
            .admit_lead(&slot.goal, lead.account, is_person)
            .await;
        if let Some(short) = short {
            return Some((short, if is_person { PERSONS_AGAIN } else { AGAIN }));
        }
        if !is_up {
            *booted = Some(now);
        }
        None
    }

    pub(super) async fn wait_for_memory(
        &self,
        slot: &Slot,
        handover: Option<&Handover>,
        lead: &Lead,
        (short, again): (CrewShortage, Duration),
    ) -> TakeUp {
        let waiting = CrewGoalWaiting {
            reason: CrewGoalWaitReason::Memory,
            worker: Some(lead.named()),
            until: None,
            detail: None,
            why: None,
            short: Some(short),
            wider: None,
        };
        self.wait_for_lead(slot, handover, Some(waiting)).await;
        let again = SignedDuration::try_from(again).unwrap_or(SignedDuration::from_secs(15));
        TakeUp::Waiting(Timestamp::now().saturating_add(again).ok())
    }
}
