//! One [`Audience`](super::Audience)'s summaries over time: when what works is looked at, what
//! was read of it and what each phone was sent last.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use cm_remote::api::{KnownProviders, SeenDigest};
use cm_remote::live::{LiveItemKind, LiveSummary};
use tokio::time::Instant;

use super::inputs::{LiveInputs, Top};
use super::pace::{self, News, Pace};
use super::stretch::Stretch;
use crate::remote::secrets::PhoneId;

/// What works is looked at no more often than this, however often things change.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// A conversation's new line changes nothing in the conversation list, so while one is in a
/// summary its line is read again this often.
const REREAD_EVERY: Duration = pace::COALESCE;

#[derive(Default)]
pub(crate) struct Track {
    /// It goes at all: any phone is of its audience.
    pub(super) is_on: bool,
    pub(crate) pace: Pace,
    pub(crate) stretch: Stretch,
    /// The same for the phones that know fewer agents, while there is an account they do not hear
    /// of.
    pub(crate) stretches_less: BTreeMap<KnownProviders, Stretch>,
    look_at: Option<Instant>,
    looked_at: Option<Instant>,
    /// When the conversations in the last summary are read again.
    reread_at: Option<Instant>,
    /// The listed conversations are being read; nothing else is looked at meanwhile.
    is_reading: bool,
    /// What changed while they were read, which that reading may have missed.
    missed: Option<Missed>,
    /// What was built last while something worked: what the grace says again.
    pub(crate) last: Option<LiveInputs>,
    /// What each phone was sent last, without its time.
    pub(crate) sent: HashMap<PhoneId, LiveSummary>,
    /// And what that said needs the person first.
    told: HashMap<PhoneId, Option<ToldTop>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Missed {
    Change,
    Force,
}

/// What a phone was told needs the person first of all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToldTop {
    pub(crate) top: Top,
    /// Its notification to the phone, whose words and answers the summary has.
    pub(crate) notified: Option<SeenDigest>,
}

impl Track {
    /// Something changed: look again soon.
    pub(crate) fn poke(&mut self, now: Instant) {
        if self.is_reading {
            self.missed.get_or_insert(Missed::Change);
        }
        self.pace.changed();
        let soonest = self.looked_at.map_or(now, |at| at + LOOK_EVERY).max(now);
        self.look_at = Some(self.look_at.map_or(soonest, |at| at.min(soonest)));
    }

    /// Something changed that goes at once.
    pub(crate) fn force(&mut self, now: Instant) {
        if self.is_reading {
            self.missed = Some(Missed::Force);
        }
        self.pace.force();
        self.poke(now);
    }

    pub(super) fn look_at(&mut self, now: Instant) {
        self.look_at = Some(now);
    }

    /// Begins with the stretch of work that `other` is in, once the server takes any.
    pub(super) fn begin_as(&mut self, other: &Self) {
        self.is_on = true;
        self.pace.block_as(&other.pace);
        self.stretch = other.stretch.clone();
        self.stretches_less.clone_from(&other.stretches_less);
    }

    /// No phone is of its audience: nothing of theirs is kept, nor waited for.
    pub(super) fn end(&mut self) {
        *self = Self {
            looked_at: self.looked_at,
            ..Self::default()
        };
    }

    pub(crate) fn is_reading(&self) -> bool {
        self.is_reading
    }

    pub(crate) fn reading(&mut self) {
        self.is_reading = true;
    }

    /// The reading came back and what it read was dealt with: what changed meanwhile is still
    /// to be said.
    pub(crate) fn read(&mut self) {
        self.is_reading = false;
        match self.missed.take() {
            Some(Missed::Change) => self.pace.changed(),
            Some(Missed::Force) => self.pace.force(),
            None => {}
        }
    }

    pub(super) fn forget(&mut self, phone: PhoneId) {
        self.sent.remove(&phone);
        self.told.remove(&phone);
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        if self.is_reading {
            return None;
        }
        [
            self.look_at,
            self.reread_at,
            self.pace.next_deadline(),
            self.stretch.next_deadline(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub(crate) fn looked(&mut self, now: Instant) {
        self.look_at = None;
        self.looked_at = Some(now);
        if self.reread_at.is_some_and(|at| at <= now) {
            self.reread_at = None;
            self.pace.changed();
        }
    }

    /// What was read went into a summary: while it holds a conversation, read it again later.
    pub(crate) fn read_again(&mut self, inputs: &LiveInputs, now: Instant) {
        let has_chat = inputs
            .items
            .iter()
            .any(|item| item.kind == LiveItemKind::Chat);
        self.reread_at = has_chat.then(|| now + REREAD_EVERY);
    }

    /// What is new to `phone` of what needs the person first, now `top`; `stands` says whether
    /// what it was told of still does.
    pub(crate) fn news(
        &self,
        phone: PhoneId,
        top: Option<&ToldTop>,
        stands: impl Fn(&Top) -> bool,
    ) -> Option<News> {
        let told = self.told.get(&phone).and_then(Option::as_ref);
        if told == top {
            return None;
        }
        match told {
            Some(told) if top.is_none() || !stands(&told.top) => Some(News::Went),
            _ => Some(News::Came),
        }
    }

    /// `phone` was told `top`; whether that was news to it.
    pub(crate) fn tell(&mut self, phone: PhoneId, top: Option<ToldTop>) -> bool {
        let told = self.told.insert(phone, top.clone());
        told.flatten() != top
    }
}
