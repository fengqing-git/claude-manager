//! What the notice window shows now, as plain state. Each source says which cards of its own
//! stand ([`Owner`]); what shows follows from those, the person's switches, quiet, whether
//! anybody is signed in, what is in front of them and what they put away. So the list is always
//! whole, and the same after any gap.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::time::Duration;

use cm_chat_proto::SubSessionRefusal;
use cm_model::{InstanceId, Language, NoticePreferences};
use cm_proto::{
    DeskNotice, DeskNoticeAccount, DeskNoticeEnd, DeskNoticeGroup, DeskNoticeLeft, DeskNoticePlace,
    DeskNotices, MAX_DESK_NOTICES, MAX_DESK_NOTICES_LEFT, SetDeskSight,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::card::{Card, Lasts, Matter, Owner};
use super::kept::PutAway;
use super::sight::Sights;
use super::words;
use crate::connection::ConnectionId;
use crate::remote::push::policy::NEEDS_YOU_AFTER;

/// A card told once is let go this long after it might first have shown.
const PASSING_KEPT: Duration = Duration::from_secs(10 * 60);
/// How long a card that left is still named.
const LEFT_KEPT: Duration = Duration::from_secs(60);
/// The clock on the wall is looked at this often while quiet lasts: a computer that slept
/// counts no time of its own.
const QUIET_LOOK: Duration = Duration::from_secs(60);

/// Now, by both clocks.
#[derive(Debug, Clone, Copy)]
pub(super) struct Moment {
    pub(super) now: Instant,
    pub(super) wall: Timestamp,
}

impl Moment {
    pub(super) fn now() -> Self {
        Self {
            now: Instant::now(),
            wall: Timestamp::now(),
        }
    }
}

/// What became of a card that went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Gone {
    pub(super) why: DeskNoticeEnd,
    /// The sub-session it asked for did not start, for this.
    pub(super) refusal: Option<SubSessionRefusal>,
}

impl From<DeskNoticeEnd> for Gone {
    fn from(why: DeskNoticeEnd) -> Self {
        Self { why, refusal: None }
    }
}

struct Entry {
    card: Card,
    /// Whoever says it stands. The first says what is on it.
    owners: Vec<Owner>,
    ready_at: Instant,
    is_in_sight: bool,
}

pub(super) struct Stack {
    epoch: String,
    revision: u32,
    entries: BTreeMap<String, Entry>,
    pub(super) put_away: PutAway,
    sights: Sights,
    preferences: NoticePreferences,
    language: Language,
    /// Nobody is signed in to Claude Manager. A daemon without a server never says so.
    is_signed_out: bool,
    /// The accounts as they are called now.
    accounts: HashMap<InstanceId, DeskNoticeAccount>,
    /// What became of the cards that went since the last look.
    ended: HashMap<String, Gone>,
    /// All that showed at the last look, past the list's limit too.
    shown: HashSet<String>,
    notices: Vec<DeskNotice>,
    more: u32,
    /// `is_signed_out` as the last list told it.
    was_signed_out: bool,
    left: VecDeque<(Instant, DeskNoticeLeft)>,
    /// News told so far, for its ids.
    told: u64,
}

impl Stack {
    pub(super) fn new(preferences: NoticePreferences, language: Language) -> Self {
        Self {
            epoch: uuid::Uuid::new_v4().to_string(),
            revision: 0,
            entries: BTreeMap::new(),
            put_away: PutAway::default(),
            sights: Sights::default(),
            preferences,
            language,
            is_signed_out: false,
            accounts: HashMap::new(),
            ended: HashMap::new(),
            shown: HashSet::new(),
            notices: Vec::new(),
            more: 0,
            was_signed_out: false,
            left: VecDeque::new(),
            told: 0,
        }
    }

    pub(super) fn follow(&mut self, preferences: NoticePreferences, language: Language) {
        self.preferences = preferences;
        self.language = language;
    }

    pub(super) fn set_signed_out(&mut self, is_signed_out: bool) {
        self.is_signed_out = is_signed_out;
    }

    pub(super) fn call_accounts(&mut self, accounts: HashMap<InstanceId, DeskNoticeAccount>) {
        self.accounts = accounts;
    }

    /// `cards` are all that `owner` says stand now; `why` tells what became of each that it said
    /// before.
    pub(super) fn set<E: Into<Gone>>(
        &mut self,
        owner: &Owner,
        cards: Vec<Card>,
        why: impl Fn(&str) -> E,
        now: Instant,
    ) {
        let gone: Vec<String> = self
            .entries
            .iter()
            .filter(|(id, entry)| {
                entry.owners.contains(owner) && cards.iter().all(|card| card.notice.id != **id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in gone {
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            entry.owners.retain(|one| one != owner);
            if entry.owners.is_empty() {
                self.end(&id, why(&id));
            }
        }
        for card in cards {
            self.put(owner, card, now);
        }
    }

    fn put(&mut self, owner: &Owner, mut card: Card, now: Instant) {
        match self.entries.get_mut(&card.notice.id) {
            Some(entry) if entry.owners.first() == Some(owner) => {
                // Said again, it is no newer.
                let since = entry.card.notice.at;
                entry.card = card;
                entry.card.notice.at = since;
            }
            Some(entry) => {
                if !entry.owners.contains(owner) {
                    entry.owners.push(owner.clone());
                }
            }
            None => {
                if self.is_signed_out {
                    // Nor does the app's own window tell anyone.
                    card.about.told_to = None;
                }
                self.entries.insert(
                    card.notice.id.clone(),
                    Entry {
                        ready_at: now + card.after,
                        owners: vec![owner.clone()],
                        is_in_sight: false,
                        card,
                    },
                );
            }
        }
    }

    /// News: `card` gets an id of its own after the one it has, and takes the place of what
    /// told of the same matters before.
    pub(super) fn tell(&mut self, mut card: Card, now: Instant) {
        self.outdate(&card.matters);
        self.told += 1;
        card.notice.id = format!("{}:{}", card.notice.id, self.told);
        let owner = match card.notice.group {
            DeskNoticeGroup::Plugin => Owner::Plugins,
            _ => Owner::News,
        };
        self.put(&owner, card, now);
    }

    /// There is a newer word on `matters`: whatever tells of any of them goes.
    fn outdate(&mut self, matters: &[Matter]) {
        let tells = |card: &Card| card.matters.iter().any(|matter| matters.contains(matter));
        let old: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| tells(&entry.card))
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            self.end(&id, DeskNoticeEnd::Over);
        }
    }

    /// The trouble `id` tells of is known to be over, whoever says it stands.
    pub(super) fn over(&mut self, id: &str) {
        self.end(id, DeskNoticeEnd::Over);
        self.put_away.forget(id);
    }

    /// What was put away and nobody says stands is news when it comes again: all of that which
    /// `is_over` says is over.
    pub(super) fn forget_over(&mut self, is_over: impl Fn(&str) -> bool) {
        let entries = &self.entries;
        self.put_away
            .forget_all(|id| !entries.contains_key(id) && is_over(id));
    }

    /// The cards `owner` says stand, and where each leads.
    pub(super) fn standing(&self, owner: &Owner) -> Vec<(String, DeskNoticePlace)> {
        self.entries
            .iter()
            .filter(|(_, entry)| entry.owners.contains(owner))
            .map(|(id, entry)| (id.clone(), entry.card.notice.opens.clone()))
            .collect()
    }

    /// Whether anyone says that the card `id` stands.
    pub(super) fn stands(&self, id: &str) -> bool {
        self.entries.contains_key(id)
    }

    /// Whether `owner` says that anything stands.
    pub(super) fn has(&self, owner: &Owner) -> bool {
        self.entries
            .values()
            .any(|entry| entry.owners.contains(owner))
    }

    fn end(&mut self, id: &str, why: impl Into<Gone>) {
        if self.entries.remove(id).is_some() {
            self.put_away.forget(id);
            self.ended.insert(id.to_owned(), why.into());
        }
    }

    /// The cards leave the window; what stands stays put away until it ends or is reminded of.
    /// Where those that told of an ended turn lead: with `isSeen` that turn is seen.
    pub(super) fn dismiss(&mut self, ids: &[String], wall: Timestamp) -> Vec<DeskNoticePlace> {
        let mut ends = Vec::new();
        for id in ids {
            let Some(entry) = self.entries.get(id) else {
                continue;
            };
            let notice = &entry.card.notice;
            if matches!(
                entry.owners.first(),
                Some(Owner::ChatEnd(_) | Owner::GoalEnd(_))
            ) {
                ends.push(notice.opens.clone());
            }
            if entry.card.lasts == Lasts::Standing {
                self.put_away.add(id, notice.reminder, wall);
            } else {
                self.end(id, DeskNoticeEnd::PutAway);
            }
        }
        ends
    }

    pub(super) fn see(&mut self, connection: ConnectionId, sight: SetDeskSight) {
        self.sights.set(connection, sight);
    }

    pub(super) fn forget_sight(&mut self, connection: ConnectionId) -> bool {
        self.sights.forget(connection)
    }

    /// Looks at everything again: the list, when it came to be another one.
    pub(super) fn update(&mut self, at: Moment) -> Option<DeskNotices> {
        self.look_around(at);
        let ids = self.visible(at);
        let mut gone: Vec<String> = self
            .shown
            .iter()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        gone.sort();
        for id in gone {
            let Gone { why, refusal } = match (self.ended.get(&id), self.entries.get(&id)) {
                (Some(gone), _) => *gone,
                (None, Some(entry)) if entry.is_in_sight => DeskNoticeEnd::Seen.into(),
                _ => DeskNoticeEnd::PutAway.into(),
            };
            self.left
                .push_back((at.now, DeskNoticeLeft { id, why, refusal }));
        }
        self.ended.clear();
        self.left.retain(|(_, left)| !ids.contains(&left.id));
        while self.left.len() > MAX_DESK_NOTICES_LEFT {
            self.left.pop_front();
        }
        let notices: Vec<DeskNotice> = ids
            .iter()
            .take(MAX_DESK_NOTICES)
            .filter_map(|id| self.entries.get(id))
            .map(|entry| self.shown_as(&entry.card.notice))
            .collect();
        let more = u32::try_from(ids.len() - notices.len()).unwrap_or(u32::MAX);
        self.shown = ids.into_iter().collect();
        let is_same = notices == self.notices
            && more == self.more
            && self.is_signed_out == self.was_signed_out;
        if is_same {
            return None;
        }
        self.notices = notices;
        self.more = more;
        self.was_signed_out = self.is_signed_out;
        self.revision += 1;
        Some(self.list(at.now))
    }

    /// The list as it was at the last look.
    pub(super) fn list(&self, now: Instant) -> DeskNotices {
        DeskNotices {
            epoch: self.epoch.clone(),
            revision: self.revision,
            notices: self.notices.clone(),
            more: self.more,
            left: self
                .left
                .iter()
                .filter(|(at, _)| now.saturating_duration_since(*at) < LEFT_KEPT)
                .map(|(_, left)| left.clone())
                .collect(),
            is_signed_out: self.is_signed_out,
        }
    }

    /// When the list may change by itself.
    pub(super) fn next_deadline(&self, at: Moment) -> Option<Instant> {
        let cards = self.entries.values().filter_map(|entry| {
            if entry.ready_at > at.now {
                return Some(entry.ready_at);
            }
            (entry.card.lasts == Lasts::Passing).then(|| entry.ready_at + PASSING_KEPT)
        });
        let quiet = self.quiet_until(at.wall).map(|until| {
            let left = Duration::try_from(until.duration_since(at.wall)).unwrap_or_default();
            at.now + left.min(QUIET_LOOK)
        });
        cards.chain(quiet).min()
    }

    /// Until when it was to be quiet, once that is past.
    pub(super) fn quiet_past(&self, wall: Timestamp) -> Option<Timestamp> {
        self.preferences.quiet_until.filter(|until| *until <= wall)
    }

    fn quiet_until(&self, wall: Timestamp) -> Option<Timestamp> {
        self.preferences.quiet_until.filter(|until| *until > wall)
    }

    /// Whether nothing is to show now, whatever stands.
    fn is_silent(&self, wall: Timestamp) -> bool {
        self.is_signed_out || self.quiet_until(wall).is_some()
    }

    fn is_wanted(&self, group: DeskNoticeGroup) -> bool {
        let of = &self.preferences;
        of.is_on
            && match group {
                DeskNoticeGroup::NeedsYou => of.needs_you,
                DeskNoticeGroup::Finished => of.finished,
                DeskNoticeGroup::Failed => of.failed,
                DeskNoticeGroup::Computer => of.computer,
                DeskNoticeGroup::Plugin => of.plugins,
            }
    }

    /// Cards that came in sight or left it, and those that had their time.
    fn look_around(&mut self, at: Moment) {
        let is_silent = self.is_silent(at.wall);
        let mut gone = Vec::new();
        for (id, entry) in &mut self.entries {
            let is_in_sight = self.sights.show(&entry.card.about);
            let was_in_sight = std::mem::replace(&mut entry.is_in_sight, is_in_sight);
            let of = entry.card.lasts;
            if of == Lasts::Standing {
                if was_in_sight && !is_in_sight {
                    entry.ready_at = at.now + NEEDS_YOU_AFTER;
                }
                continue;
            }
            if is_in_sight {
                gone.push((id.clone(), DeskNoticeEnd::Seen));
            }
        }
        for (id, entry) in &self.entries {
            let is_told = |by: &String| self.entries.contains_key(by);
            if entry.ready_at > at.now && entry.card.told_by.iter().any(is_told) {
                gone.push((id.clone(), DeskNoticeEnd::Over));
                continue;
            }
            let of = entry.card.lasts;
            if of == Lasts::Standing || entry.is_in_sight || entry.ready_at > at.now {
                continue;
            }
            let is_passing = of == Lasts::Passing;
            if !self.is_wanted(entry.card.notice.group) || is_passing && is_silent {
                gone.push((id.clone(), DeskNoticeEnd::PutAway));
            } else if is_passing && at.now >= entry.ready_at + PASSING_KEPT {
                gone.push((id.clone(), DeskNoticeEnd::Over));
            }
        }
        for (id, why) in gone {
            self.end(&id, why);
        }
    }

    /// The ids of what is to show, in order.
    fn visible(&self, at: Moment) -> Vec<String> {
        if self.is_silent(at.wall) {
            return Vec::new();
        }
        let mut shown: Vec<(&String, &DeskNotice)> = self
            .entries
            .iter()
            .filter(|(id, entry)| {
                let notice = &entry.card.notice;
                entry.ready_at <= at.now
                    && !entry.is_in_sight
                    && self.is_wanted(notice.group)
                    && !self.put_away.holds(id, notice.reminder)
            })
            .map(|(id, entry)| (id, &entry.card.notice))
            .collect();
        shown.sort_by_key(|(id, notice)| {
            (notice.group != DeskNoticeGroup::NeedsYou, notice.at, *id)
        });
        shown.into_iter().map(|(id, _)| id.clone()).collect()
    }

    /// `notice` as it goes out: its account as it is called now, and no more than the person
    /// lets a card say.
    fn shown_as(&self, notice: &DeskNotice) -> DeskNotice {
        let mut notice = notice.clone();
        if let Some(account) = &mut notice.source.account
            && let Some(known) = self.accounts.get(&account.id)
        {
            account.clone_from(known);
        }
        let shows_content = self.preferences.shows_content;
        notice.brief = words::brief(&notice, self.language, shows_content);
        if !shows_content {
            words::hide(&mut notice);
        }
        notice
    }
}

#[cfg(test)]
#[path = "stack_tests.rs"]
mod tests;
