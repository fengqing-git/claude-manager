//! What needs the person rings on an iPhone's Live Activity first, where the phone and the server
//! can (`docs/daemon-chat/remote.md`, 有事要你時先由靈動島響): its notification is held meanwhile
//! and then joins the others without a sound. The server only says that Apple took the alert, not
//! that the phone rang, so a minute later, where nobody dealt with it, the same notification comes
//! again with a sound of its own. Whatever else the server says, or nothing, lets it ring at once,
//! and one that rings and that the server did not take is tried again, whether the Live Activity
//! was asked first or not: once too often rather than never. The phone may have one all the same
//! whose answer was lost, so it goes again as the same one, which makes no second sound there,
//! and only so often; one the server was out of reach for goes for as long as it stands.
//!
//! Plain state, each entry under its phone and collapse tag; `actor/alerts.rs` sends.

use std::collections::HashMap;
use std::time::Duration;

use tokio::time::Instant;

use crate::remote::push::crew::{Subject, Told};
use crate::remote::push::crew_told::Owed;
use crate::remote::push::send::PushRefusal;
use crate::remote::push::{CrewPending, Held, Ringing};
use crate::remote::secrets::PhoneId;

/// How long the server has to say that Apple took the alert.
pub(crate) const ANSWER_WITHIN: Duration = Duration::from_secs(3);
/// Once the Live Activity rang and nobody dealt with it, the notification rings this much later.
pub(crate) const AGAIN_AFTER: Duration = Duration::from_secs(60);
/// When one the server did not take is tried again; the last goes on.
const RETRY_AFTER: [Duration; 4] = [
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(2 * 60),
    Duration::from_secs(5 * 60),
];
/// One that did reach the server, which did not say that it took it, goes so often again.
pub(crate) const TRIES_AGAIN: usize = 5;
/// One the phone may have goes as the same one again for so long; after that, another sound is no
/// repetition.
const SAME_FOR: Duration = Duration::from_secs(30 * 60);
/// When one rings whose need went and may be back as it was, or that an earlier daemon left.
pub(crate) const SOON: Duration = Duration::from_secs(5);

/// A notification as it was handed to the server.
#[derive(Clone, Copy)]
pub(crate) struct Sent {
    pub(crate) number: u64,
    /// When it says that it was made: by that and its tag the phone knows it again.
    pub(crate) made: u64,
    pub(crate) at: Instant,
}

/// How one that is to ring went in vain so far.
#[derive(Clone, Copy, Default)]
struct Tries {
    /// How often: the wait grows with it.
    all: usize,
    /// How often the server was reached.
    reached: usize,
    /// It was not as the last one went.
    was_away: bool,
    /// The one the phone may have, as it went first.
    same: Option<Sent>,
}

#[derive(Clone, Copy)]
enum Stage {
    /// The notification is held until then at the longest; `asked` is the submission that asks
    /// the server to alert the phone.
    Waits {
        since: Instant,
        until: Instant,
        asked: Option<u64>,
    },
    /// It is to ring by itself then.
    Rings { at: Instant },
    /// It is on its way to ring, and whether the server took it is yet to be heard, once it was
    /// handed to it.
    Out { sent: Option<Sent> },
}

struct Entry {
    held: Held,
    about: String,
    stage: Stage,
    tries: Tries,
}

impl Entry {
    fn is_crew(&self) -> bool {
        matches!(self.held, Held::Crew(_))
    }

    /// No notification of it comes, whatever the server says.
    fn is_live_only(&self) -> bool {
        *self.held.ringing() == Ringing::LiveOnly
    }

    fn is_unasked(&self) -> bool {
        matches!(self.stage, Stage::Waits { asked: None, .. })
    }

    /// It goes to ring now.
    fn ring(&mut self) -> Held {
        self.stage = Stage::Out { sent: None };
        let ringing = Ringing::Aloud(self.about.clone());
        self.held.clone().with_ringing(ringing)
    }
}

/// A notification to send now, as its [`Ringing`] says.
pub(crate) struct Released {
    pub(crate) phone: PhoneId,
    pub(crate) tag: String,
    pub(crate) held: Held,
}

/// One whose time to ring by itself has come.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Due {
    pub(crate) phone: PhoneId,
    pub(crate) tag: String,
    /// It went out before, and the server did not take it.
    pub(crate) is_again: bool,
}

#[derive(Default)]
pub(crate) struct Alerts {
    entries: HashMap<(PhoneId, String), Entry>,
    /// What an earlier daemon left to ring, until the pairings are read.
    left: Vec<Owed>,
    /// What of 協作 is yet to ring changed since it was kept.
    is_changed: bool,
}

impl Alerts {
    /// `held` is to come once `phone`'s Live Activity rang for what it is `about`, or did not.
    pub(crate) fn hold(
        &mut self,
        phone: PhoneId,
        tag: String,
        held: Held,
        about: String,
        now: Instant,
    ) {
        let stage = Stage::Waits {
            since: now,
            until: now + ANSWER_WITHIN,
            asked: None,
        };
        let entry = Entry {
            held,
            about,
            stage,
            tries: Tries::default(),
        };
        self.put(phone, tag, entry);
    }

    fn put(&mut self, phone: PhoneId, tag: String, entry: Entry) {
        self.is_changed |= entry.is_crew();
        self.entries.insert((phone, tag), entry);
    }

    fn get(&mut self, phone: PhoneId, tag: &str) -> Option<&mut Entry> {
        self.entries.get_mut(&(phone, tag.to_owned()))
    }

    /// Whether an alert is asked for and not answered.
    pub(crate) fn is_asking(&self) -> bool {
        self.entries
            .values()
            .any(|entry| matches!(entry.stage, Stage::Waits { asked: Some(_), .. }))
    }

    /// Whether anything waits that no alert was asked for.
    pub(crate) fn has_unasked(&self) -> bool {
        self.entries.values().any(Entry::is_unasked)
    }

    /// Whether what waits for `phone` under `tag` is `about` that, and yet to be asked for.
    pub(crate) fn is_unasked(&self, phone: PhoneId, tag: &str, about: &str) -> bool {
        self.entries
            .get(&(phone, tag.to_owned()))
            .is_some_and(|entry| entry.about == about && entry.is_unasked())
    }

    /// The submission `seq` asks for the alert of what waits for `phone` under `tag`.
    pub(crate) fn asked(&mut self, phone: PhoneId, tag: &str, seq: u64, now: Instant) {
        if let Some(Entry {
            stage: Stage::Waits { until, asked, .. },
            ..
        }) = self.get(phone, tag)
        {
            *asked = Some(seq);
            *until = now + ANSWER_WITHIN;
        }
    }

    /// What no alert was asked for though it waited when the summaries were read, as another
    /// thing needs the person first: it rings by itself.
    pub(crate) fn passed_over(&mut self, read_at: Instant) -> Vec<Released> {
        self.release(
            |stage| matches!(stage, Stage::Waits { since, asked: None, .. } if since <= read_at),
        )
    }

    /// What the submission `seq` asked for comes, without a sound where the server `has_alerted`
    /// the phone.
    pub(crate) fn answered(
        &mut self,
        seq: u64,
        has_alerted: impl Fn(PhoneId) -> bool,
        now: Instant,
    ) -> Vec<Released> {
        let is_answered =
            |stage: Stage| matches!(stage, Stage::Waits { asked: Some(asked), .. } if asked == seq);
        let mut released = Vec::new();
        for ((phone, tag), entry) in &mut self.entries {
            if !is_answered(entry.stage) || !has_alerted(*phone) || entry.is_live_only() {
                continue;
            }
            let at = now + AGAIN_AFTER;
            entry.stage = Stage::Rings { at };
            let ringing = Ringing::Quiet(entry.about.clone());
            released.push(Released {
                phone: *phone,
                tag: tag.clone(),
                held: entry.held.clone().with_ringing(ringing),
            });
        }
        released.extend(self.release(is_answered));
        released
    }

    /// What waited for an answer long enough: it rings now.
    pub(crate) fn overdue(&mut self, now: Instant) -> Vec<Released> {
        self.release(|stage| matches!(stage, Stage::Waits { until, .. } if until <= now))
    }

    /// Everything yet to ring: nobody may be there to send it later.
    pub(crate) fn all(&mut self) -> Vec<Released> {
        self.release(|stage| !matches!(stage, Stage::Out { .. }))
    }

    fn release(&mut self, is_now: impl Fn(Stage) -> bool) -> Vec<Released> {
        self.retain(|_, entry| !(entry.is_live_only() && is_now(entry.stage)));
        let mut released: Vec<Released> = self
            .entries
            .iter_mut()
            .filter(|(_, entry)| is_now(entry.stage))
            .map(|((phone, tag), entry)| Released {
                phone: *phone,
                tag: tag.clone(),
                held: entry.ring(),
            })
            .collect();
        released.sort_by(|one, other| (one.phone, &one.tag).cmp(&(other.phone, &other.tag)));
        released
    }

    /// What is to ring by itself now.
    pub(crate) fn due(&self, now: Instant) -> Vec<Due> {
        let mut due: Vec<Due> = self
            .entries
            .iter()
            .filter_map(|((phone, tag), entry)| match entry.stage {
                Stage::Rings { at } if at <= now => Some(Due {
                    phone: *phone,
                    tag: tag.clone(),
                    is_again: entry.tries.all > 0,
                }),
                _ => None,
            })
            .collect();
        due.sort_by(|one, other| (one.phone, &one.tag).cmp(&(other.phone, &other.tag)));
        due
    }

    /// The server is in reach again: what it was not for goes now. What it did not take itself
    /// keeps its time, or a connection that comes and goes would use up its tries.
    pub(crate) fn try_now(&mut self, now: Instant) {
        for entry in self.entries.values_mut() {
            let was_away = entry.tries.was_away;
            if let Stage::Rings { at } = &mut entry.stage
                && was_away
            {
                *at = now.min(*at);
            }
        }
    }

    /// One that is due waits until `at`.
    pub(crate) fn put_off(&mut self, phone: PhoneId, tag: &str, until: Instant) {
        if let Some(Entry {
            stage: Stage::Rings { at },
            ..
        }) = self.get(phone, tag)
        {
            *at = until;
        }
    }

    /// One that is due goes.
    pub(crate) fn ring(&mut self, phone: PhoneId, tag: &str) -> Option<Held> {
        self.get(phone, tag).map(Entry::ring)
    }

    /// When the last one that rang for what is `about` that says it was made, where `phone` may
    /// have it and one that comes now is to be taken for it.
    pub(crate) fn same_as(
        &self,
        phone: PhoneId,
        tag: &str,
        about: &str,
        now: Instant,
    ) -> Option<u64> {
        let entry = self.entries.get(&(phone, tag.to_owned()))?;
        let same = entry.tries.same.filter(|_| entry.about == about)?;
        (now.saturating_duration_since(same.at) < SAME_FOR).then_some(same.made)
    }

    /// The notification `sent`, made for `held`, goes to `phone` under `tag` and rings for what
    /// it is `about`: whatever was yet to ring there is done with once the server took this one.
    pub(crate) fn rings_for(
        &mut self,
        phone: PhoneId,
        tag: &str,
        held: Held,
        about: String,
        sent: Sent,
    ) {
        let before = self.get(phone, tag).filter(|entry| entry.about == about);
        let entry = Entry {
            tries: before.map(|entry| entry.tries).unwrap_or_default(),
            held,
            about,
            stage: Stage::Out { sent: Some(sent) },
        };
        self.put(phone, tag.to_owned(), entry);
    }

    /// Whether any is on its way to ring that the server is yet to say it took.
    pub(crate) fn has_out(&self) -> bool {
        self.entries
            .values()
            .any(|entry| matches!(entry.stage, Stage::Out { .. }))
    }

    /// What the server said of the notification `number`, which went to `phone` under `tag`; no
    /// number where the one that is to ring could not even go. `is_linked` says that the computer
    /// is connected to it, so that no answer means one that was lost. One that was to ring and
    /// did not arrive is tried again, unless the phone takes none or it had its tries.
    pub(crate) fn went(
        &mut self,
        phone: PhoneId,
        tag: &str,
        number: Option<u64>,
        result: Result<(), PushRefusal>,
        is_linked: bool,
        now: Instant,
    ) {
        let Some(entry) = self.get(phone, tag) else {
            return;
        };
        if result.is_err_and(PushRefusal::takes_none) {
            self.drop(phone, tag);
            return;
        }
        // Of the one without a sound, or one before that which is on its way now, it says
        // nothing of whether the person was rung for.
        let sent = match entry.stage {
            Stage::Out { sent } if sent.map(|sent| sent.number) == number => sent,
            _ => return,
        };
        let Err(refusal) = result else {
            self.drop(phone, tag);
            return;
        };
        let tries = &mut entry.tries;
        let wait = RETRY_AFTER[tries.all.min(RETRY_AFTER.len() - 1)];
        tries.all += 1;
        if let Some(sent) = sent.filter(|_| refusal.may_have_come()) {
            let is_same = tries.same.is_some_and(|same| same.made == sent.made);
            tries.same = tries.same.filter(|_| is_same).or(Some(sent));
        }
        let has_reached = match refusal {
            PushRefusal::Unreachable => false,
            PushRefusal::Other => is_linked,
            _ => true,
        };
        tries.reached += usize::from(has_reached);
        tries.was_away = !has_reached;
        if tries.reached > TRIES_AGAIN {
            self.drop(phone, tag);
        } else {
            entry.stage = Stage::Rings { at: now + wait };
        }
    }

    /// Whether anything is yet to ring for `phone` under `tag`.
    pub(crate) fn has(&self, phone: PhoneId, tag: &str) -> bool {
        self.entries.contains_key(&(phone, tag.to_owned()))
    }

    /// Nothing is left to say of it.
    pub(crate) fn drop(&mut self, phone: PhoneId, tag: &str) {
        let entry = self.entries.remove(&(phone, tag.to_owned()));
        self.is_changed |= entry.is_some_and(|entry| entry.is_crew());
    }

    /// What the notifications under `tag` are about needs nobody any more. A task's question that
    /// is back as it was is told no second time, so what is yet to ring for it looks again soon.
    pub(crate) fn settled(&mut self, tag: &str, now: Instant) {
        self.retain(|(_, of), entry| {
            if of != tag {
                return true;
            }
            let is_task = matches!(
                &entry.held,
                Held::Crew(CrewPending {
                    subject: Subject::Task(_),
                    ..
                })
            );
            if is_task && matches!(entry.stage, Stage::Waits { .. }) {
                entry.stage = Stage::Rings { at: now + SOON };
            }
            is_task
        });
    }

    pub(crate) fn forget(&mut self, phone: PhoneId) {
        self.retain(|(of, _), _| *of != phone);
    }

    fn retain(&mut self, mut is_kept: impl FnMut(&(PhoneId, String), &mut Entry) -> bool) {
        let mut is_changed = false;
        self.entries.retain(|slot, entry| {
            let is_kept = is_kept(slot, entry);
            is_changed |= !is_kept && entry.is_crew();
            is_kept
        });
        self.is_changed |= is_changed;
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.entries
            .values()
            .filter_map(|entry| match entry.stage {
                Stage::Waits { until, .. } => Some(until),
                Stage::Rings { at } => Some(at),
                Stage::Out { .. } => None,
            })
            .min()
    }

    /// Whether what of 協作 is yet to ring changed since the last time.
    pub(crate) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.is_changed)
    }

    /// Puts what of 協作 is yet to ring beside what was told, for a daemon that starts after this
    /// one: conversations end with it.
    pub(crate) fn keep(&self, told: &mut Told) {
        for ((phone, _), entry) in &self.entries {
            if let Held::Crew(pending) = &entry.held {
                let owed = Owed {
                    phone: *phone,
                    subject: pending.subject.clone(),
                    about: entry.about.clone(),
                };
                owed.keep(told);
            }
        }
        self.left.iter().for_each(|owed| owed.keep(told));
    }

    /// Takes out of `told` what an earlier daemon left to ring.
    pub(crate) fn restore(&mut self, told: &mut Told) {
        self.left.extend(Owed::take(told));
    }

    /// What an earlier daemon left does so soon. `tag_of` is the collapse tag of one of a phone's
    /// subjects, while the phone is paired.
    pub(crate) fn take_up(
        &mut self,
        tag_of: impl Fn(PhoneId, &Subject) -> Option<String>,
        now: Instant,
    ) {
        for owed in std::mem::take(&mut self.left) {
            self.is_changed = true;
            let Owed {
                phone,
                subject,
                about,
            } = owed;
            let Some(tag) = tag_of(phone, &subject) else {
                continue;
            };
            let held = Held::Crew(CrewPending {
                subject,
                is_withdrawal: false,
                ringing: Ringing::default(),
            });
            let entry = Entry {
                held,
                about,
                stage: Stage::Rings { at: now + SOON },
                tries: Tries::default(),
            };
            self.put(phone, tag, entry);
        }
    }
}

#[cfg(test)]
#[path = "alert_tests.rs"]
mod tests;
