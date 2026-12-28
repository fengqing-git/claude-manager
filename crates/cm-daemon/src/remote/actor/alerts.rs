//! Notifications that let the phone's Live Activity ring first ([`crate::remote::live::alert`]):
//! which do, what the server is asked for them and how each goes in the end. What is yet to ring
//! goes before the computer sleeps, phone remote control is turned off or the daemon stops; what
//! of 協作 the server did not take even then rings once the next daemon runs.

use std::collections::HashSet;
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::time::{Instant, timeout, timeout_at};

use super::live::IOS;
use super::push::UNREGISTERED;
use super::{Actor, Internal};
use crate::remote::live::Audience;
use crate::remote::live::alert::{Due, Released};
use crate::remote::live::send::LiveAnswer;
use crate::remote::push::crew_said::{chat_of, said_of};
use crate::remote::push::send::PushRefusal;
use crate::remote::push::{Held, Ringing};
use crate::remote::secrets::PhoneId;

/// The feature of a phone that decides a member's command from its notification and lets its Live
/// Activity ring first, as the contract words it.
const QUICK_APPROVE: &str = "quickApprove";
/// How long a daemon that stops waits for the server to take what is yet to ring, and then for
/// the rest to be kept: together less than it waits for all of this (`Remote::stopped`).
const STOPPING: Duration = Duration::from_secs(2);
const KEEPING: Duration = Duration::from_millis(800);

/// How a notification that needs the person goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// Once the phone's Live Activity rang, or did not.
    AfterLive,
    Quiet,
    Aloud,
    /// Not at all: what is asked now is another thing, whose own notification is to come, or
    /// only the Live Activity may ring and cannot now.
    Nowhere,
}

/// What became of a notification that was to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Outcome {
    /// The server has it, or it waits for the phone's Live Activity.
    Sent,
    /// There is nothing to say to the phone.
    Nothing,
    /// It could not be made as things are now.
    Failed,
}

impl Actor {
    /// Whether `phone`'s app decides a member's command from its notification, and lets its Live
    /// Activity ring first where it has one.
    pub(super) fn is_quick(&self, phone: PhoneId) -> bool {
        self.rows
            .get(&phone)
            .is_some_and(|row| row.features.iter().any(|word| word == QUICK_APPROVE))
    }

    /// Whether the server may be asked to alert a phone now.
    fn may_alert(&self, now: Instant) -> bool {
        self.live.knows_hurry
            && self.may_send_live()
            && self.sleeping.is_none()
            && !self.live.quick.pace.is_blocked(now)
            && self.live.may_hurry(now)
    }

    /// Whether `phone`'s Live Activity may be let ring now, if it has one.
    fn may_ring_live(&self, phone: PhoneId, now: Instant) -> bool {
        let is_iphone = self.rows.get(&phone).is_some_and(|row| row.platform == IOS);
        is_iphone && self.is_quick(phone) && self.may_alert(now)
    }

    /// `held` was to go to `phone` under `tag`, which had its day's notifications: where that
    /// needs the person, the Live Activity still rings for it.
    pub(super) fn ring_live_only(&mut self, phone: PhoneId, tag: String, held: Held, now: Instant) {
        if *held.ringing() == Ringing::Unsettled && self.may_ring_live(phone, now) {
            self.pushes.throttle.told_otherwise(phone, tag, now);
            self.push_held(phone, held.with_ringing(Ringing::LiveOnly));
        }
    }

    /// How what is `about` that now goes to `phone`, where it was `ringing`; `will_tell` says
    /// that its own notification is to come.
    pub(super) fn way(
        &self,
        phone: PhoneId,
        ringing: &Ringing,
        about: &str,
        will_tell: bool,
        now: Instant,
    ) -> Way {
        match ringing {
            Ringing::Unsettled | Ringing::LiveOnly if self.may_ring_live(phone, now) => {
                Way::AfterLive
            }
            Ringing::LiveOnly => Way::Nowhere,
            Ringing::Quiet(of) if of == about => Way::Quiet,
            Ringing::Quiet(of) | Ringing::Aloud(of) if of != about && will_tell => Way::Nowhere,
            _ => Way::Aloud,
        }
    }

    /// Holds back what is `about` that until the server said whether the phone's Live Activity
    /// is alerted to it.
    pub(super) fn hold_back(
        &mut self,
        phone: PhoneId,
        tag: &str,
        held: Held,
        about: String,
        now: Instant,
    ) {
        self.live
            .alerts
            .hold(phone, tag.to_owned(), held, about, now);
        self.ask_alerts();
    }

    /// Asks the server to alert the phones that something waits for: after what is being read
    /// or asked now, which may be about the same.
    pub(super) fn ask_alerts(&mut self) {
        let is_busy = self.live.quick.is_reading() || self.live.alerts.is_asking();
        if is_busy || !self.live.alerts.has_unasked() {
            return;
        }
        let now = Instant::now();
        if self.may_alert(now) {
            self.look_live(Audience::Quick, now, true);
        }
        if !self.live.quick.is_reading() {
            // Nothing works, or nothing may be asked: no summary goes.
            self.pass_over(Audience::Quick, now);
        }
    }

    /// What waited when the summaries were read at `read_at` and is not asked for with them
    /// rings by itself.
    pub(super) fn pass_over(&mut self, audience: Audience, read_at: Instant) {
        if audience == Audience::Quick {
            let released = self.live.alerts.passed_over(read_at);
            self.release(released);
        }
    }

    /// The server answered the submission `seq`, or did not take it: `alerted` are the phones it
    /// alerted.
    pub(super) fn on_alerts_answered(
        &mut self,
        seq: u64,
        alerted: &HashSet<PhoneId>,
        now: Instant,
    ) {
        let released = self
            .live
            .alerts
            .answered(seq, |phone| alerted.contains(&phone), now);
        self.release(released);
        self.ask_alerts();
    }

    pub(super) fn alerted_by(&self, answer: &LiveAnswer) -> HashSet<PhoneId> {
        let Some(pairings) = self.pairings() else {
            return HashSet::new();
        };
        let is_alerted = |device| answer.has_alerted(device);
        pairings
            .phones
            .iter()
            .filter(|(_, keys)| is_alerted(keys.device))
            .map(|(phone, _)| *phone)
            .collect()
    }

    pub(super) fn tick_alerts(&mut self, now: Instant) {
        let overdue = self.live.alerts.overdue(now);
        self.release(overdue);
        for due in self.live.alerts.due(now) {
            let Due { phone, tag, .. } = due;
            let throttle = &self.pushes.throttle;
            let not_before = if due.is_again {
                throttle.not_again_before(phone, &tag, now)
            } else {
                throttle.not_before(phone, &tag, now)
            };
            if let Some(until) = not_before {
                self.live.alerts.put_off(phone, &tag, until);
                continue;
            }
            let Some(held) = self.live.alerts.ring(phone, &tag) else {
                continue;
            };
            let goes = if !self.may_ring(phone, &held) {
                None
            } else if due.is_again {
                self.pushes.throttle.goes_again(phone, tag.clone(), now);
                Some(held)
            } else {
                // Not at all once the phone had its day.
                self.pushes.throttle.offer(phone, tag.clone(), held, now)
            };
            match goes {
                Some(held) => self.push_held(phone, held),
                None => self.live.alerts.drop(phone, &tag),
            }
        }
    }

    /// Whether `held` is to ring at `phone` by itself: it still needs the person, no phone shows
    /// it at this moment, and what is asked now is not told of its own accord yet.
    fn may_ring(&self, phone: PhoneId, held: &Held) -> bool {
        let is_registered = self
            .rows
            .get(&phone)
            .is_some_and(|row| row.push_state != UNREGISTERED);
        if !is_registered {
            return false;
        }
        let pending = match held {
            Held::Chat(pending) => {
                return self.pushes.policy.still_needs(&pending.chat)
                    && !self.is_shown_on_a_phone(&pending.chat);
            }
            Held::Crew(pending) => pending,
        };
        let Ok(view) = self.shared.crews.view() else {
            // It is tried again: how things stand is not known.
            return true;
        };
        let subject = &pending.subject;
        let is_asked = said_of(&view, subject, None).is_some_and(|said| {
            pending.ringing.about() == Some(said.about.as_str())
                || !self.pushes.crew.will_tell(subject)
        });
        is_asked && !self.is_crew_shown(subject, chat_of(&view, subject).as_ref())
    }

    pub(super) fn push_held(&mut self, phone: PhoneId, held: Held) {
        match held {
            Held::Chat(pending) => self.push_soon(phone, pending),
            Held::Crew(pending) => self.push_crew_soon(phone, pending),
        }
    }

    fn release(&mut self, released: Vec<Released>) {
        for Released { phone, held, .. } in released {
            self.push_held(phone, held);
        }
    }

    /// Everything yet to ring goes now, as nobody may be there to send it in its time.
    pub(super) fn ring_all(&mut self) {
        let released = self.live.alerts.all();
        if !released.is_empty() {
            tracing::info!(count = released.len(), "what was yet to ring goes at once");
        }
        self.release(released);
    }

    /// What became of the notification that was to go to `phone` under `tag`, `ringing` so.
    pub(super) fn settle_outcome(
        &mut self,
        phone: PhoneId,
        tag: &str,
        ringing: &Ringing,
        outcome: Outcome,
    ) {
        match (outcome, ringing) {
            (Outcome::Sent, _) | (_, Ringing::Unsettled | Ringing::LiveOnly) => {}
            (Outcome::Nothing, _) => self.live.alerts.drop(phone, tag),
            // The one that rings comes in any case.
            (Outcome::Failed, Ringing::Quiet(_)) => {}
            (Outcome::Failed, Ringing::Aloud(_)) => {
                let (result, now) = (Err(PushRefusal::Unreachable), Instant::now());
                self.live.alerts.went(phone, tag, None, result, true, now);
            }
        }
    }

    /// Waits for the server's word on what went out to ring as the daemon stops, and leaves what
    /// it did not take to the next one, with all that was told.
    pub(super) async fn finish_alerts(&mut self, internal: &mut mpsc::UnboundedReceiver<Internal>) {
        let until = Instant::now() + STOPPING;
        while self.live.alerts.has_out() {
            let Ok(Some(event)) = timeout_at(until, internal.recv()).await else {
                break;
            };
            if matches!(
                event,
                Internal::Stood { .. } | Internal::CrewStood { .. } | Internal::Pushed { .. }
            ) {
                self.on_internal(event).await;
            }
        }
        self.keep_crew_told();
        if timeout(KEEPING, self.crew_told.finish()).await.is_err() {
            tracing::warn!("what is yet to ring of the crew was not kept in time");
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_remote::api::PhoneFeature;

    use super::*;

    #[test]
    fn the_feature_is_worded_as_the_contract_has_it() {
        let word = serde_json::to_value(PhoneFeature::QuickApprove).unwrap();
        assert_eq!(word, QUICK_APPROVE);
    }
}
