//! What each account that takes tasks has left of its Claude usage, as its Claude Code last
//! said, and what that means for the scheduler: room, nearly full (no new tasks), or a limit
//! reached until it resets. Readings come in per window kind as Claude Code names them
//! (`five_hour`, `seven_day`, `seven_day_opus`…); each kind counts for the 5-hour or the
//! weekly window.

use std::collections::{BTreeMap, HashMap};

use cm_model::InstanceId;
use cm_proto::{
    NEARLY_FULL_FIVE_HOUR_PERCENT, NEARLY_FULL_WEEKLY_PERCENT, TeamQuotaReading, TeamQuotaState,
    TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};

/// Most window kinds kept per account; Claude Code names a handful.
const MAX_KINDS: usize = 16;
/// How long a reading that says no reset time counts.
const UNDATED_FOR: SignedDuration = SignedDuration::from_mins(30);
/// A weekly limit this close to its reset waits for it, like a 5-hour one.
pub(in crate::team) const WEEKLY_WAIT: SignedDuration = SignedDuration::from_hours(1);
/// A limit whose window Claude did not name counts as weekly when it resets later than this.
const FIVE_HOURS: SignedDuration = SignedDuration::from_hours(5);

/// One window kind of one account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) struct Reading {
    /// 0–100, when a share was said.
    pub(in crate::team) used_percent: Option<u8>,
    pub(in crate::team) resets_at: Option<Timestamp>,
    pub(in crate::team) is_limited: bool,
    pub(in crate::team) observed_at: Timestamp,
}

impl Reading {
    /// Whether it still says something at `now`: its window has not reset since.
    pub(in crate::team) fn is_current(&self, now: Timestamp) -> bool {
        match self.resets_at {
            Some(resets_at) => resets_at > now,
            None => self.observed_at + UNDATED_FOR > now,
        }
    }

    /// When the limit it reports ends.
    pub(in crate::team) fn limited_until(&self) -> Timestamp {
        self.resets_at
            .unwrap_or_else(|| self.observed_at + UNDATED_FOR)
    }
}

/// Whether two readings of one kind are of the same window, not one after it reset: they say
/// the same reset, to within a minute (`/usage` and the events round it differently).
fn is_same_window(earlier: &Reading, later: &Reading) -> bool {
    match (earlier.resets_at, later.resets_at) {
        (Some(earlier), Some(later)) => {
            earlier.duration_since(later).abs() < SignedDuration::from_mins(1)
        }
        _ => false,
    }
}

/// The window a kind counts for; `None` for what is not a subscription window (extra usage
/// credits, a gateway's spend limit).
pub(in crate::team) fn window_of(kind: &str) -> Option<TeamQuotaWindow> {
    if kind.starts_with("five_hour") {
        Some(TeamQuotaWindow::FiveHour)
    } else if kind.starts_with("seven_day") {
        Some(TeamQuotaWindow::Weekly)
    } else {
        None
    }
}

/// The share of a window from which an account takes no new tasks.
fn nearly_full_at(window: TeamQuotaWindow) -> u8 {
    match window {
        TeamQuotaWindow::FiveHour => NEARLY_FULL_FIVE_HOUR_PERCENT,
        TeamQuotaWindow::Weekly => NEARLY_FULL_WEEKLY_PERCENT,
    }
}

/// The kind a reached limit is kept under when its message did not name the window: by how
/// far away its reset is.
pub(in crate::team) fn unnamed_kind(until: Timestamp, now: Timestamp) -> &'static str {
    if until > now + FIVE_HOURS {
        "seven_day"
    } else {
        "five_hour"
    }
}

/// What an account's readings mean at one moment.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::team) struct Standing {
    /// The 5-hour window, then the weekly one, as far as current readings say.
    pub(in crate::team) windows: Vec<TeamQuotaReading>,
    /// A limit reached: the window, and until when.
    pub(in crate::team) limited: Option<(TeamQuotaWindow, Timestamp)>,
    /// Close to a limit: the window, and when it resets.
    pub(in crate::team) nearly_full: Option<(TeamQuotaWindow, Option<Timestamp>)>,
}

impl Standing {
    pub(in crate::team) fn state(&self) -> TeamQuotaState {
        if self.limited.is_some() {
            TeamQuotaState::Limited
        } else if self.nearly_full.is_some() {
            TeamQuotaState::NearlyFull
        } else {
            TeamQuotaState::Available
        }
    }

    /// Whether its tasks go to someone else rather than wait: a weekly limit not about to
    /// reset.
    pub(in crate::team) fn hands_over(&self, now: Timestamp) -> bool {
        self.limited.is_some_and(|(window, until)| {
            window == TeamQuotaWindow::Weekly && until > now + WEEKLY_WAIT
        })
    }
}

#[derive(Debug, Default)]
pub(in crate::team) struct QuotaBook {
    accounts: HashMap<InstanceId, BTreeMap<String, Reading>>,
}

impl QuotaBook {
    /// Keeps `reading` of `kind` unless an earlier-observed one would replace a later one;
    /// whether it was kept.
    pub(in crate::team) fn observe(
        &mut self,
        account: InstanceId,
        kind: &str,
        mut reading: Reading,
    ) -> bool {
        let kinds = self.accounts.entry(account).or_default();
        if let Some(kept) = kinds.get(kind) {
            // Of two at the same moment, the one that says the limit is reached wins.
            let is_older = reading.observed_at < kept.observed_at
                || (reading.observed_at == kept.observed_at
                    && kept.is_limited
                    && !reading.is_limited);
            // A `rate_limit_event` may leave the share out: the one said last in the same
            // window still holds.
            if reading.used_percent.is_none()
                && !reading.is_limited
                && is_same_window(kept, &reading)
            {
                reading.used_percent = kept.used_percent;
            }
            if is_older || *kept == reading {
                return false;
            }
        } else if kinds.len() >= MAX_KINDS {
            return false;
        }
        kinds.insert(kind.to_owned(), reading);
        true
    }

    /// Stops going by what keeps `account` from new tasks, as when a person has it try now:
    /// each current reading at a limit, or close to one, reads as not yet read until its
    /// Claude Code says again (a limit it is still at comes back with its next run). The
    /// readings it changed.
    pub(in crate::team) fn lift(
        &mut self,
        account: InstanceId,
        now: Timestamp,
    ) -> Vec<(String, Reading)> {
        let Some(kinds) = self.accounts.get_mut(&account) else {
            return Vec::new();
        };
        let mut lifted = Vec::new();
        for (kind, reading) in kinds.iter_mut() {
            let Some(window) = window_of(kind) else {
                continue;
            };
            let holds_back = reading.is_limited
                || reading
                    .used_percent
                    .is_some_and(|used| used >= nearly_full_at(window));
            if !holds_back || !reading.is_current(now) {
                continue;
            }
            *reading = Reading {
                used_percent: None,
                resets_at: reading.resets_at,
                is_limited: false,
                observed_at: now,
            };
            lifted.push((kind.clone(), *reading));
        }
        lifted
    }

    pub(in crate::team) fn forget(&mut self, account: InstanceId) {
        self.accounts.remove(&account);
    }

    /// The accounts with readings.
    pub(in crate::team) fn accounts(&self) -> impl Iterator<Item = InstanceId> + '_ {
        self.accounts.keys().copied()
    }

    /// Every kind an account's Claude Code reported, current or not.
    pub(in crate::team) fn readings(&self, account: InstanceId) -> Vec<(String, Reading)> {
        self.accounts
            .get(&account)
            .map(|kinds| {
                kinds
                    .iter()
                    .map(|(kind, reading)| (kind.clone(), *reading))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The newest reading of an account, of any kind.
    pub(in crate::team) fn last_observed(&self, account: InstanceId) -> Option<Timestamp> {
        self.accounts
            .get(&account)?
            .values()
            .map(|reading| reading.observed_at)
            .max()
    }

    pub(in crate::team) fn standing(&self, account: InstanceId, now: Timestamp) -> Standing {
        let Some(kinds) = self.accounts.get(&account) else {
            return Standing::default();
        };
        let mut standing = Standing::default();
        for window in [TeamQuotaWindow::FiveHour, TeamQuotaWindow::Weekly] {
            let current: Vec<&Reading> = kinds
                .iter()
                .filter(|(kind, reading)| {
                    window_of(kind) == Some(window) && reading.is_current(now)
                })
                .map(|(_, reading)| reading)
                .collect();
            if current.is_empty() {
                continue;
            }
            let limits: Vec<Timestamp> = current
                .iter()
                .filter(|reading| reading.is_limited)
                .map(|reading| reading.limited_until())
                .collect();
            let fullest = current
                .iter()
                .max_by_key(|reading| (reading.used_percent, reading.observed_at))
                .copied();
            let used_percent = if limits.is_empty() {
                fullest.and_then(|reading| reading.used_percent)
            } else {
                Some(100)
            };
            let resets_at = limits
                .iter()
                .max()
                .copied()
                .or_else(|| fullest.and_then(|reading| reading.resets_at));
            let observed_at = current
                .iter()
                .map(|reading| reading.observed_at)
                .max()
                .unwrap_or(now);
            if let Some(until) = limits.iter().max() {
                let is_later = standing.limited.is_none_or(|(_, earlier)| {
                    window == TeamQuotaWindow::Weekly || *until > earlier
                });
                if is_later {
                    standing.limited = Some((window, *until));
                }
            } else if let Some(used) = used_percent
                && used >= nearly_full_at(window)
                && (standing.nearly_full.is_none() || window == TeamQuotaWindow::Weekly)
            {
                standing.nearly_full = Some((window, resets_at));
            }
            standing.windows.push(TeamQuotaReading {
                window,
                used_percent,
                resets_at,
                is_limited: !limits.is_empty(),
                observed_at,
            });
        }
        if standing.limited.is_some() {
            standing.nearly_full = None;
        }
        standing
    }

    /// The next moment a standing changes by itself: a limit or nearly-full window resets.
    pub(in crate::team) fn next_change(&self, now: Timestamp) -> Option<Timestamp> {
        self.accounts
            .values()
            .flat_map(BTreeMap::values)
            .filter(|reading| reading.is_current(now))
            .filter(|reading| {
                reading.is_limited
                    || reading.used_percent.is_some_and(|used| {
                        used >= NEARLY_FULL_FIVE_HOUR_PERCENT.min(NEARLY_FULL_WEEKLY_PERCENT)
                    })
            })
            .map(Reading::limited_until)
            .min()
    }
}

#[cfg(test)]
#[path = "book_tests.rs"]
mod tests;
