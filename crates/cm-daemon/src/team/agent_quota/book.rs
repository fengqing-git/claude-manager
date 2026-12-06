//! What each agent on this computer has left of its usage, as its sources last said: every
//! window kept per agent under its kind, the newest reading of a kind winning, and judged as
//! an account's readings are (`quota::book::judge`): a limit reached rests the agent until
//! the window resets, a window close to one takes it no new work. A window of one model or
//! family counts only when the agent runs that model ([`Scope`]). Kept in memory only: after a
//! restart each source is read again before the agent's first start.

use std::collections::{BTreeMap, HashMap};

use cm_proto::{TeamQuotaReading, TeamQuotaSource, TeamQuotaWindow};
use jiff::Timestamp;

use super::super::quota::book::{self, Reading, Standing, holds_back, is_same_window, window_of};
use super::super::quota::scoped::scope_of;
use super::scope::Scope;
use super::window::{MAX_WINDOWS, Snapshot};

/// Most window kinds kept per agent.
const MAX_KINDS: usize = 2 * MAX_WINDOWS;
/// A weekly-or-longer limit read longer ago than this, whose source failed to read it again
/// since, no longer holds the agent back: the sign-in may have ended while the user bought more.
const UNCONFIRMED_AFTER: jiff::SignedDuration = jiff::SignedDuration::from_hours(1);

/// One window of one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    reading: Reading,
    class: TeamQuotaWindow,
    minutes: Option<u32>,
    name: Option<String>,
    source: TeamQuotaSource,
    /// Its place in what its source listed, for showing windows in the vendor's order.
    order: usize,
}

#[derive(Debug, Default)]
pub(in crate::team) struct AgentBook {
    agents: HashMap<String, BTreeMap<String, Kept>>,
    /// What each agent runs, for its named windows.
    scopes: HashMap<String, Scope>,
    /// Since when reading a source of an agent fails, by agent and source.
    failing: HashMap<(String, TeamQuotaSource), Timestamp>,
}

impl AgentBook {
    /// Keeps what `snapshot` says of `agent`'s windows, and drops windows its source said
    /// before and no longer names (the plan lost them). Whether anything changed.
    pub(in crate::team) fn observe(&mut self, agent: &str, snapshot: &Snapshot) -> bool {
        let mut has_changed = false;
        let named: Vec<String> = snapshot
            .windows
            .iter()
            .map(super::window::Window::kind)
            .collect();
        for (order, (window, kind)) in snapshot.windows.iter().zip(&named).enumerate() {
            let kept = Kept {
                reading: Reading {
                    used_percent: Some(window.percent()),
                    resets_at: window.resets_at,
                    is_limited: window.is_limited,
                    observed_at: snapshot.observed_at,
                },
                class: window.class(),
                minutes: window.minutes,
                name: window.name.clone(),
                source: snapshot.source,
                order,
            };
            has_changed |= self.keep(agent, kind, kept);
        }
        if let Some(kinds) = self.agents.get_mut(agent) {
            let before = kinds.len();
            kinds.retain(|kind, kept| {
                kept.source != snapshot.source
                    || kept.reading.observed_at >= snapshot.observed_at
                    || named.contains(kind)
            });
            has_changed |= kinds.len() != before;
        }
        has_changed
    }

    /// Keeps what a host Claude Code said of one window, under Claude Code's own name for it
    /// (`five_hour`, `seven_day`, `seven_day_opus`…): a run's `rate_limit_event` or `/usage`.
    /// Whether it changed anything.
    pub(in crate::team) fn observe_claude(
        &mut self,
        agent: &str,
        kind: &str,
        reading: Reading,
        said: Option<&str>,
    ) -> bool {
        let Some(class) = window_of(kind) else {
            return false;
        };
        // A model's own window as accounts name it (`quota::scoped`); one of every model
        // (`seven_day_oauth_apps`) is unnamed, as `seven_day` is.
        let (minutes, name, order) = match class {
            TeamQuotaWindow::FiveHour => (300, None, 0),
            TeamQuotaWindow::Weekly => match scope_of(kind, said) {
                Some(name) => (10_080, Some(name), 2),
                None => (10_080, None, 1),
            },
        };
        let kept = Kept {
            reading,
            class,
            minutes: Some(minutes),
            name,
            source: TeamQuotaSource::ClaudeCode,
            order,
        };
        self.keep(agent, kind, kept)
    }

    fn keep(&mut self, agent: &str, kind: &str, mut kept: Kept) -> bool {
        let kinds = self.agents.entry(agent.to_owned()).or_default();
        if let Some(earlier) = kinds.get(kind) {
            let is_older = kept.reading.observed_at < earlier.reading.observed_at
                || (kept.reading.observed_at == earlier.reading.observed_at
                    && earlier.reading.is_limited
                    && !kept.reading.is_limited);
            // A `rate_limit_event` may leave the share out: the one said last in the same
            // window still holds.
            if kept.reading.used_percent.is_none()
                && !kept.reading.is_limited
                && is_same_window(&earlier.reading, &kept.reading)
            {
                kept.reading.used_percent = earlier.reading.used_percent;
            }
            if is_older || *earlier == kept {
                return false;
            }
        } else if kinds.len() >= MAX_KINDS {
            return false;
        }
        kinds.insert(kind.to_owned(), kept);
        true
    }

    /// What `agent`'s readings mean at `now`, with every current window listed on its own:
    /// unnamed ones by length, then named ones in their source's order.
    /// What `agent` runs from now on, for which of its named windows limit it.
    pub(in crate::team) fn set_scope(&mut self, agent: &str, scope: Scope) {
        self.scopes.insert(agent.to_owned(), scope);
    }

    /// A read of `agent`'s `source` failed at `at`.
    pub(in crate::team) fn read_failed(
        &mut self,
        agent: &str,
        source: TeamQuotaSource,
        at: Timestamp,
    ) {
        self.failing.entry((agent.to_owned(), source)).or_insert(at);
    }

    /// A read of `agent`'s `source` worked.
    pub(in crate::team) fn read_worked(&mut self, agent: &str, source: TeamQuotaSource) {
        self.failing.remove(&(agent.to_owned(), source));
    }

    /// Whether `kept` is a weekly-or-longer limit nobody could confirm for over an hour.
    fn is_stale(&self, agent: &str, kept: &Kept, now: Timestamp) -> bool {
        kept.class == TeamQuotaWindow::Weekly
            && kept.reading.is_limited
            && kept.reading.observed_at + UNCONFIRMED_AFTER <= now
            && self
                .failing
                .get(&(agent.to_owned(), kept.source))
                .is_some_and(|since| *since >= kept.reading.observed_at)
    }

    /// Whether `kept` limits `agent`: an unnamed window always, a named one for its model, or
    /// for model family `family` when one is given.
    fn limits(&self, agent: &str, family: Option<&str>, kept: &Kept) -> bool {
        kept.name.as_deref().is_none_or(|name| match family {
            Some(family) => name.eq_ignore_ascii_case(family),
            None => self
                .scopes
                .get(agent)
                .is_some_and(|scope| scope.limits(name)),
        })
    }

    /// What `agent`'s readings mean at `now`, judged by the windows that limit it, with every
    /// current window listed on its own: unnamed ones by length, then named ones in their
    /// source's order.
    pub(in crate::team) fn standing(&self, agent: &str, now: Timestamp) -> Standing {
        self.judged(agent, None, now, false)
    }

    /// As [`AgentBook::standing`] for work in model family `family` (the agent's own model's
    /// without one), with only the windows that limit that work listed. An agent whose
    /// families each have their own usage is limited as a whole only by unnamed windows.
    pub(in crate::team) fn limiting(
        &self,
        agent: &str,
        family: Option<&str>,
        now: Timestamp,
    ) -> Standing {
        let whole = self
            .scopes
            .get(agent)
            .is_some_and(Scope::has_families)
            .then_some("");
        self.judged(agent, family.or(whole), now, true)
    }

    fn judged(
        &self,
        agent: &str,
        family: Option<&str>,
        now: Timestamp,
        is_limiting_only: bool,
    ) -> Standing {
        let Some(kinds) = self.agents.get(agent) else {
            return Standing::default();
        };
        let limiting = || {
            kinds
                .values()
                .filter(|kept| self.limits(agent, family, kept) && !self.is_stale(agent, kept, now))
        };
        let mut standing = book::judge(limiting().map(|kept| (kept.class, &kept.reading)), now);
        let mut current: Vec<&Kept> = kinds
            .values()
            .filter(|kept| kept.reading.is_current(now))
            .filter(|kept| {
                !is_limiting_only
                    || (self.limits(agent, family, kept) && !self.is_stale(agent, kept, now))
            })
            .collect();
        current.sort_by_key(|kept| (kept.name.is_some(), kept.order, kept.minutes));
        standing.windows = current
            .into_iter()
            .map(|kept| TeamQuotaReading {
                window: kept.class,
                minutes: kept.minutes,
                name: kept.name.clone(),
                source: Some(kept.source),
                used_percent: kept.reading.used_percent,
                resets_at: kept.reading.resets_at,
                is_limited: kept.reading.is_limited,
                is_stale: self.is_stale(agent, kept, now),
                observed_at: kept.reading.observed_at,
                runs_out_at: None,
            })
            .collect();
        standing
    }

    /// Stops going by what keeps `agent` from new tasks, as when a person has it try now: its
    /// readings at or close to a limit read as not yet read until a source says again.
    /// Whether any changed.
    pub(in crate::team) fn lift(&mut self, agent: &str, now: Timestamp) -> bool {
        let Some(kinds) = self.agents.get_mut(agent) else {
            return false;
        };
        let mut lifted = false;
        for kept in kinds.values_mut() {
            if !holds_back(kept.class, &kept.reading) || !kept.reading.is_current(now) {
                continue;
            }
            kept.reading = Reading {
                used_percent: None,
                resets_at: kept.reading.resets_at,
                is_limited: false,
                observed_at: now,
            };
            lifted = true;
        }
        lifted
    }

    /// Forgets every agent `keep` refuses: removed, or no longer a member anywhere.
    pub(in crate::team) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.agents.retain(|agent, _| keep(agent));
        self.scopes.retain(|agent, _| keep(agent));
        self.failing.retain(|(agent, _), _| keep(agent));
    }
}

#[cfg(test)]
#[path = "book_tests.rs"]
mod tests;
