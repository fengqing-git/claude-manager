//! An account's Antigravity as a worker: what its usage says, and what keeps it from working,
//! both as the account's own was last read (`crate::agy`). Its models share their limits in
//! groups, a family each (`SignIn::family`): a limit of one rests only the tasks that run in it.
//! With an API key there is no usage to read at all.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    CrewProblem, ErrorCode, ProviderQuota, ProviderQuotaGroup, ProviderQuotaWindow, ProviderSetup,
    ProviderSignIn, ProviderStatus, QuotaWindowKind, TeamMemberRef, TeamQuotaReading,
    TeamQuotaSource, TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};
use tokio::sync::broadcast;

use super::{Kind, SignIn, Stood};
use crate::crew::engine::{Unfit, account_antigravity};
use crate::crew::{Crew, State};
use crate::providers::accounts::ProviderAccounts;
use crate::team::quota::book::nearly_full_at;

/// How long a reading counts that says no reset, as the others' do.
const UNDATED: SignedDuration = SignedDuration::from_mins(30);
/// How often a rest nobody knows the end of has the usage read again.
const ASK_AGAIN: Duration = Duration::from_secs(30 * 60);
const GEMINI: &str = "Gemini";
const OTHERS: &str = "Claude/GPT";

/// What the crew calls the models whose limits `group` is about, by the word an account's quota
/// and a conversation have for them; as those of this computer's Antigravity are called.
pub(in crate::crew) fn family_of_group(group: &str) -> Option<&'static str> {
    match group {
        "gemini" => Some(GEMINI),
        "other" => Some(OTHERS),
        _ => None,
    }
}

/// The same of the models that share their limits with `model`, as a conversation counts them.
fn family_of_model(model: &str) -> &'static str {
    if model.starts_with("gemini") {
        GEMINI
    } else {
        OTHERS
    }
}

/// One set of limits for all there is.
fn is_of_all(group: &ProviderQuotaGroup) -> bool {
    matches!(group.id.as_str(), "" | "unnamed")
}

/// What the crew asks of the accounts' Antigravity.
pub(in crate::crew) struct Antigravity {
    accounts: Arc<dyn ProviderAccounts>,
    /// When each was told to go on against what was read before (`crew.endRest`).
    lifted: Mutex<HashMap<InstanceId, Timestamp>>,
    /// Whom the service turned down, as whoever each account's worked then (`sign_ins`).
    refused: Mutex<HashMap<InstanceId, u64>>,
}

impl Antigravity {
    pub(in crate::crew) fn new(accounts: Arc<dyn ProviderAccounts>) -> Self {
        Self {
            accounts,
            lifted: Mutex::default(),
            refused: Mutex::default(),
        }
    }

    fn lifted(&self) -> MutexGuard<'_, HashMap<InstanceId, Timestamp>> {
        self.lifted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Each account whose sign-in, trouble or usage changed.
    pub(super) fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.accounts.changes()
    }

    /// What its latest reading says of `family` at `now`, of all of them for none. Asks nothing
    /// of anybody.
    pub(super) fn stood(&self, account: InstanceId, family: Option<&str>, now: Timestamp) -> Stood {
        let lifted = self.lifted().get(&account).copied();
        let quota = self.accounts.quota(account);
        quota
            .map(|quota| stood(&quota, family, lifted, now))
            .unwrap_or_default()
    }

    /// What was read so far of what holds it back counts no more, nor does it that the service
    /// turned it down: a person says so.
    pub(super) fn lift(&self, account: InstanceId) {
        self.lifted().insert(account, Timestamp::now());
        self.refused().remove(&account);
    }

    fn refused(&self) -> MutexGuard<'_, HashMap<InstanceId, u64>> {
        self.refused.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One of `sign_in`'s tasks met `problem`; whether its account knows of it too. What only a
    /// person ends keeps it from trying again as whoever it works as now.
    pub(super) fn turned_down(&self, sign_in: &SignIn, problem: CrewProblem) -> bool {
        let TeamMemberRef::Antigravity(account) = sign_in.worker else {
            return false;
        };
        if sign_in.needs_person_for(problem) {
            let works_as = self.accounts.sign_ins(account);
            self.refused().insert(account, works_as);
        }
        self.problem(account).is_some()
    }

    /// Whether nothing changed since the service turned it down: Google may switch off an
    /// account that insists.
    pub(super) fn stays_down(&self, sign_in: &SignIn) -> bool {
        let TeamMemberRef::Antigravity(account) = sign_in.worker else {
            return false;
        };
        let refused = self.refused().get(&account).copied();
        refused.is_some_and(|works_as| works_as == self.accounts.sign_ins(account))
    }

    /// What keeps it from working, as last seen; what nobody read yet keeps it from nothing.
    pub(super) fn problem(&self, account: InstanceId) -> Option<Unfit> {
        problem(self.accounts.status(account).as_ref())
    }

    /// It goes by an API key, of which nobody can say how much is left.
    pub(in crate::crew) fn has_key(&self, account: InstanceId) -> bool {
        let status = self.accounts.status(account);
        status.is_some_and(|status| matches!(status.sign_in, ProviderSignIn::ApiKey { .. }))
    }
}

impl Crew {
    /// What the readings of `account`'s Antigravity say, each window with when it runs out at
    /// the rate it is used.
    pub(super) fn antigravity_stood(
        &self,
        account: InstanceId,
        family: Option<&str>,
        now: Timestamp,
    ) -> Stood {
        let mut stood = self.antigravity.stood(account, family, now);
        let worker = TeamMemberRef::Antigravity(account);
        self.team.forecast_windows(&worker, &mut stood.windows, now);
        stood
    }

    /// What `worker` was turned down for, while only a person has it try again.
    pub(in crate::crew) fn stays_down(&self, worker: &TeamMemberRef) -> Option<Unfit> {
        let sign_in = SignIn::from(worker);
        if !self.antigravity.stays_down(&sign_in) {
            return None;
        }
        let state = self.state();
        let found = state.workers.get(&sign_in)?;
        let Kind::Unavailable {
            problem,
            is_trying: false,
            ..
        } = found.kind
        else {
            return None;
        };
        Some(Unfit {
            problem,
            detail: found.detail.clone(),
        })
    }

    /// Has the usage of an account read once in a while whose Antigravity rests without anybody
    /// knowing until when: only that ends such a rest by itself. Else each turn has it read, and
    /// nothing asks Google by the clock.
    pub(super) fn keep_antigravity_read(&self) {
        let resting: HashSet<InstanceId> = {
            let state = self.state();
            let unknown = state
                .workers
                .iter()
                .filter(|(_, found)| matches!(found.kind, Kind::Resting { shown: None, .. }));
            unknown
                .filter_map(|(sign_in, _)| match sign_in.worker {
                    TeamMemberRef::Antigravity(account) => Some(account),
                    TeamMemberRef::Account(_)
                    | TeamMemberRef::Codex(_)
                    | TeamMemberRef::Agent(_)
                    | TeamMemberRef::Unknown => None,
                })
                .collect()
        };
        for account in resting {
            let key = format!("agy quota {account}");
            if !self.antigravity.has_key(account) && self.limits.once_in(&key, ASK_AGAIN) {
                self.antigravity.accounts.need_quota(account);
            }
        }
    }
}

impl State {
    /// The family of the models that a task of `account`'s Antigravity with `model` runs in, by
    /// the one the account picks where it names none; `None` while nobody knows that.
    pub(super) fn antigravity_family(
        &self,
        account: InstanceId,
        model: Option<&str>,
    ) -> Option<String> {
        let named = model.map(str::trim).filter(|model| !model.is_empty());
        let family = match named {
            Some(model) => family_of_model(model),
            None => {
                let accounts = self.antigravity.as_ref()?;
                family_of_model(&accounts.models(account).default_model?)
            }
        };
        Some(family.to_owned())
    }
}

/// Until when `quota` says that `family`'s limit is used up, where it says an end.
pub(in crate::crew) fn limited_until(
    quota: &ProviderQuota,
    family: Option<&str>,
    now: Timestamp,
) -> Option<Timestamp> {
    stood(quota, family, None, now).limited.flatten()
}

/// `family`: what limits its models; none: what is read of all, at a limit only where every
/// group of them is.
fn stood(
    quota: &ProviderQuota,
    family: Option<&str>,
    lifted: Option<Timestamp>,
    now: Timestamp,
) -> Stood {
    let Some(read_at) = quota.read_at else {
        return Stood::default();
    };
    let is_lifted = lifted.is_some_and(|at| at >= read_at);
    let is_alone = quota.groups.len() == 1;
    let mut all = Vec::new();
    for group in &quota.groups {
        let own = family_of_group(&group.id);
        let limits_it = is_of_all(group) || family.is_none() || own == family;
        if limits_it {
            let name = own.map(str::to_owned).or_else(|| group.name.clone());
            let name = name.filter(|_| !is_alone);
            all.push((
                is_of_all(group),
                group_stood(group, name, read_at, is_lifted, now),
            ));
        }
    }
    let of_all = all.iter().filter(|(is_of_all, _)| *is_of_all);
    let limited = of_all
        .filter_map(|(_, stood)| stood.limited)
        .reduce(later)
        .or_else(|| {
            let limits: Option<Vec<_>> = all.iter().map(|(_, stood)| stood.limited).collect();
            // The first group that goes on has it go on.
            limits?.into_iter().reduce(sooner)
        });
    Stood {
        windows: all
            .into_iter()
            .flat_map(|(_, stood)| stood.windows)
            .collect(),
        limited,
    }
}

/// `None` inside is an end nobody knows.
fn later(one: Option<Timestamp>, other: Option<Timestamp>) -> Option<Timestamp> {
    Some(one?.max(other?))
}

fn sooner(one: Option<Timestamp>, other: Option<Timestamp>) -> Option<Timestamp> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.min(other)),
        (known, None) | (None, known) => known,
    }
}

/// `name`: what its windows are of, where there are others beside them.
fn group_stood(
    group: &ProviderQuotaGroup,
    name: Option<String>,
    read_at: Timestamp,
    is_lifted: bool,
    now: Timestamp,
) -> Stood {
    let is_undated_current = read_at + UNDATED > now;
    let is_full = |window: &ProviderQuotaWindow| group.is_reached && window.percent >= 100;
    let current = group
        .windows
        .iter()
        .filter(|window| window.resets_at.map_or(is_undated_current, |at| at > now));
    let mut limits = Vec::new();
    let mut windows = Vec::new();
    for window in current {
        let class = match window.kind {
            QuotaWindowKind::FiveHour => TeamQuotaWindow::FiveHour,
            QuotaWindowKind::Weekly | QuotaWindowKind::Other => TeamQuotaWindow::Weekly,
        };
        let is_limited = is_full(window);
        let is_forgiven = is_lifted && (is_limited || window.percent >= nearly_full_at(class));
        if is_limited && !is_forgiven {
            limits.push(window.resets_at);
        }
        windows.push(TeamQuotaReading {
            window: class,
            minutes: window.minutes,
            name: name.clone(),
            source: Some(TeamQuotaSource::AgentCommand),
            used_percent: (!is_forgiven).then_some(window.percent),
            resets_at: window.resets_at,
            is_limited: is_limited && !is_forgiven,
            is_stale: false,
            observed_at: read_at,
            runs_out_at: None,
        });
    }
    // Used up, and none of its windows says so: nobody says when that is over.
    let is_of_no_window = group.is_reached && !group.windows.iter().any(is_full);
    if is_of_no_window && is_undated_current && !is_lifted {
        limits.push(None);
    }
    Stood {
        windows,
        limited: limits.into_iter().reduce(later),
    }
}

fn problem(status: Option<&ProviderStatus>) -> Option<Unfit> {
    let known = account_antigravity::known_problem(status);
    if known.is_some() {
        return known;
    }
    let ProviderSetup::Failed { error } = &status?.setup else {
        return None;
    };
    Some(Unfit {
        problem: if error.code == ErrorCode::ProviderNotInstalled {
            CrewProblem::ProgramMissing
        } else {
            CrewProblem::CannotStart
        },
        detail: String::new(),
    })
}

#[cfg(test)]
#[path = "antigravity_tests.rs"]
mod tests;
