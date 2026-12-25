//! What phones were told of 協作, and what is yet to ring there, as they are kept across daemons
//! ([`super::crew`], `live/alert.rs`): one that starts tells what those before it did not, whether
//! they stopped or crashed, and nothing twice.
//!
//! One map holds it all, for the sake of what older versions kept there: under a goal's id what
//! it was told to wait for, and all else under keys of its own, which an older daemon takes for
//! goals that are no more.

use std::collections::{BTreeMap, BTreeSet};

use cm_remote::api::CrewGoalNeed;
use jiff::{SignedDuration, Timestamp};

use super::crew_news::Subject;
use crate::remote::secrets::PhoneId;

/// What is kept.
pub(crate) type Told = BTreeMap<String, CrewGoalNeed>;

/// Begins the key of what a task, or what else a goal asks, was told with.
const TOLD: &str = "told|";
/// Begins the key that says since when that is kept.
const SINCE: &str = "since|";
/// Begins the key of one yet to ring.
const OWED: &str = "owed|";
/// Once the clock was set back, what is asked from this much earlier on is news.
const JUST_NOW: SignedDuration = SignedDuration::from_mins(1);

/// What was told.
#[derive(Debug, Clone)]
pub(super) struct Record {
    /// Since when that is kept. What needed the person before counts as told: nobody knows
    /// whether it was.
    since: Timestamp,
    /// What each goal was told to wait for.
    goals: Told,
    /// What each task was last told with, and all that waited in a goal beside that.
    told: BTreeMap<Subject, BTreeSet<String>>,
    is_changed: bool,
}

impl Record {
    /// Nothing told yet, to be kept from `now` on: in whole milliseconds, as the store keeps
    /// when something was asked.
    pub(super) fn new(now: Timestamp) -> Self {
        Self {
            since: Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now),
            goals: Told::new(),
            told: BTreeMap::new(),
            is_changed: false,
        }
    }

    /// Goes on from what earlier daemons `kept`. Where none of them kept any of it, that begins
    /// with this one.
    pub(super) fn restore(&mut self, kept: Told) {
        let mut since = None;
        for (key, need) in kept {
            if let Some(at) = key.strip_prefix(SINCE) {
                since = at.parse().ok();
            } else if let Some(key) = key.strip_prefix(TOLD) {
                if let Some((subject, key)) = subject_of(key) {
                    self.told.entry(subject).or_default().insert(key);
                }
            } else {
                self.goals.insert(key, need);
            }
        }
        match since {
            Some(since) => self.since = since,
            None => self.is_changed = true,
        }
    }

    /// The clock says `now`. Set back to before all this began, it would have whatever is asked
    /// count as told.
    pub(super) fn go_by(&mut self, now: Timestamp) {
        if now < self.since {
            self.since = now.checked_sub(JUST_NOW).unwrap_or(now);
            self.is_changed = true;
        }
    }

    /// Whether something of `at` is older than all that is kept.
    pub(super) fn is_older(&self, at: Timestamp) -> bool {
        at < self.since
    }

    /// Whether `subject` was told with `key`, which needs the person since `at`.
    pub(super) fn knows(&self, subject: &Subject, key: &str, at: Timestamp) -> bool {
        let is_told = |told: &BTreeSet<String>| told.contains(key);
        self.is_older(at) || self.told.get(subject).is_some_and(is_told)
    }

    /// `subject` is told, with `keys`: all that waits there now.
    pub(super) fn tell(&mut self, subject: Subject, keys: BTreeSet<String>) {
        if self.told.get(&subject) != Some(&keys) {
            self.told.insert(subject, keys);
            self.is_changed = true;
        }
    }

    /// `key` of `subject` went: were it back, that would be news.
    pub(super) fn went(&mut self, subject: &Subject, key: &str) {
        if let Some(told) = self.told.get_mut(subject) {
            self.is_changed |= told.remove(key);
        }
    }

    pub(super) fn tell_goal(&mut self, goal: &str, need: CrewGoalNeed) {
        self.is_changed |= self.goals.insert(goal.to_owned(), need) != Some(need);
    }

    /// What each goal was told to wait for.
    pub(super) fn goals(&self) -> &Told {
        &self.goals
    }

    /// `subject` is over, or a goal went on: what it needs next is news.
    pub(super) fn forget(&mut self, subject: &Subject) {
        self.is_changed |= match subject {
            Subject::Goal(id) => self.goals.remove(id).is_some(),
            _ => self.told.remove(subject).is_some(),
        };
    }

    /// Keeps only what is of something that `is_there`.
    pub(super) fn retain(&mut self, is_there: impl Fn(&Subject) -> bool) {
        let before = self.goals.len() + self.told.len();
        self.goals
            .retain(|id, _| is_there(&Subject::Goal(id.clone())));
        self.told.retain(|subject, _| is_there(subject));
        self.is_changed |= before != self.goals.len() + self.told.len();
    }

    /// All of it, to be kept.
    pub(super) fn all(&self) -> Told {
        let told = self.told.iter().flat_map(|(subject, keys)| {
            let kept = subject.kept_as();
            keys.iter()
                .filter_map(move |key| kept.map(|(kind, id)| format!("{TOLD}{kind}|{id}|{key}")))
        });
        let since = format!("{SINCE}{}", self.since);
        let mut all = self.goals.clone();
        all.extend(told.chain([since]).map(|key| (key, CrewGoalNeed::Unknown)));
        all
    }

    /// Whether it changed since the last time.
    pub(super) fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.is_changed)
    }
}

/// The subject a key begins with, and what comes after it.
fn subject_of(key: &str) -> Option<(Subject, String)> {
    let mut parts = key.splitn(3, '|');
    let subject = Subject::kept(parts.next()?, parts.next()?)?;
    Some((subject, parts.next()?.to_owned()))
}

/// One yet to ring at a phone.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Owed {
    pub(crate) phone: PhoneId,
    pub(crate) subject: Subject,
    /// What it rings for, by which one question is told from the next; empty where that is not
    /// known, as nothing went out for it yet.
    pub(crate) about: String,
}

impl Owed {
    /// Its key; none of what no later daemon would tell.
    fn key(&self) -> Option<String> {
        let (kind, id) = self.subject.kept_as()?;
        Some(format!("{OWED}{}|{kind}|{id}|{}", self.phone, self.about))
    }

    fn of(key: &str) -> Option<Self> {
        let (phone, rest) = key.strip_prefix(OWED)?.split_once('|')?;
        let (subject, about) = subject_of(rest)?;
        Some(Self {
            phone: phone.parse().ok()?,
            subject,
            about,
        })
    }

    /// Puts it into what is kept.
    pub(crate) fn keep(&self, told: &mut Told) {
        told.extend(self.key().map(|key| (key, CrewGoalNeed::Unknown)));
    }

    /// Takes all such out of what was kept.
    pub(crate) fn take(told: &mut Told) -> Vec<Self> {
        let keys = told.extract_if(OWED.to_owned().., |key, _| key.starts_with(OWED));
        keys.filter_map(|(key, _)| Self::of(&key)).collect()
    }
}

#[cfg(test)]
#[path = "crew_told_tests.rs"]
mod tests;
