//! When the phones and the desk hear that an account reached a usage limit, and that it is back:
//! once each, per account and window, across restarts (the database keeps what was told). A limit
//! is reached while a current reading of its window says so; it is back once no current reading
//! does, because the window reset or a later reading has room. Of a limit that some models share,
//! a reading that leaves it out says neither. A limit first heard of long after it was read is
//! kept without a notification, so that its end is still told.
//!
//! Each provider's limits stand apart: a reading of one says nothing of another's.

use std::collections::BTreeMap;

use cm_model::{InstanceId, Provider};
use cm_proto::{
    CodexQuota, CodexQuotaWindow, CodexWindowKind, ProviderProblem, ProviderQuota,
    ProviderQuotaGroup, ProviderQuotaWindow, ProviderSignIn, ProviderStatus, QuotaWindowKind,
};
use cm_remote::api::{
    ANTIGRAVITY_WINDOW, CODEX_FIVE_HOUR, CODEX_OTHER, CODEX_WEEKLY, CODEX_WORKSPACE, QuotaSpan,
    is_quota_kind,
};
use cm_store::QuotaAlertRecord;
use jiff::{SignedDuration, Timestamp};

use crate::team::UsageWindow;

/// A reached limit read longer ago than this is not news any more.
const FRESH: SignedDuration = SignedDuration::from_hours(1);
/// The plain name of [`CODEX_WORKSPACE`]: what the company or the workspace lets its people use, a
/// limit without an end that anybody says.
pub(crate) const WORKSPACE: &str = "workspace";
/// How the name ends of a window that some models share.
const FIVE_HOUR: &str = "five_hour";
const WEEKLY: &str = "weekly";
const OTHER: &str = "other";

/// What is told about one account's window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuotaAlert {
    pub(crate) account: InstanceId,
    /// The account's name, as the notification's title.
    pub(crate) name: String,
    /// The window as the phones' contract names it: Claude's as Claude Code does, another
    /// provider's with whose it is ([`whose`]).
    pub(crate) kind: String,
    pub(crate) event: AlertEvent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlertEvent {
    /// Reached, until then.
    Reached {
        until: Timestamp,
    },
    /// Reached, and nobody says until when.
    ReachedUndated,
    Restored,
}

impl AlertEvent {
    /// When what was reached is over, where that is known.
    pub(crate) fn until(self) -> Option<Timestamp> {
        match self {
            Self::Reached { until } => Some(until),
            Self::ReachedUndated | Self::Restored => None,
        }
    }
}

/// Whose window `kind` is, and that window's plain name: Claude Code's, or `other` for one of
/// another length; of Antigravity's what follows its own beginning.
pub(crate) fn whose(kind: &str) -> (Provider, &str) {
    if let Some(name) = kind.strip_prefix(ANTIGRAVITY_WINDOW) {
        return (Provider::Antigravity, name);
    }
    let name = match kind {
        CODEX_FIVE_HOUR => "five_hour",
        CODEX_WEEKLY => "seven_day",
        CODEX_OTHER => "other",
        CODEX_WORKSPACE => WORKSPACE,
        claudes => return (Provider::Claude, claudes),
    };
    (Provider::Codex, name)
}

/// `window` of Codex's as the phones' contract names it.
pub(super) fn codex_kind(window: CodexWindowKind) -> &'static str {
    match window {
        CodexWindowKind::FiveHour => CODEX_FIVE_HOUR,
        CodexWindowKind::Weekly => CODEX_WEEKLY,
        CodexWindowKind::Other => CODEX_OTHER,
    }
}

/// The window that `group`'s models share, as the phones' contract names it. `None` for Claude's
/// and Codex's, which have names of their own, and for one that makes no name.
pub(super) fn shared_kind(
    provider: Provider,
    group: &str,
    window: QuotaWindowKind,
) -> Option<String> {
    let whose = match provider {
        Provider::Claude | Provider::Codex => return None,
        Provider::Antigravity => ANTIGRAVITY_WINDOW,
    };
    let window = match window {
        QuotaWindowKind::FiveHour => FIVE_HOUR,
        QuotaWindowKind::Weekly => WEEKLY,
        QuotaWindowKind::Other => OTHER,
    };
    let between = if group.is_empty() { "" } else { "_" };
    Some(format!("{whose}{group}{between}{window}")).filter(|kind| is_quota_kind(kind))
}

/// The models that share the window called `name` by [`whose`], and its length: `None` where
/// every model does.
pub(crate) fn shared_window(name: &str) -> (Option<&str>, QuotaSpan) {
    let ends = [
        (FIVE_HOUR, QuotaSpan::FiveHour),
        (WEEKLY, QuotaSpan::Weekly),
        (OTHER, QuotaSpan::Unknown),
    ];
    let found = ends
        .into_iter()
        .find_map(|(end, span)| Some((name.strip_suffix(end)?, span)));
    let (group, span) = found.unwrap_or((name, QuotaSpan::Unknown));
    let group = group.trim_end_matches('_');
    (Some(group).filter(|group| !group.is_empty()), span)
}

/// What was told, by account and window.
#[derive(Debug, Default)]
pub(super) struct Alerts {
    told: BTreeMap<(InstanceId, String), QuotaAlertRecord>,
}

/// What one look at an account's windows came to: the records to keep, and what to tell.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Outcome {
    pub(super) records: Vec<QuotaAlertRecord>,
    pub(super) alerts: Vec<QuotaAlert>,
}

/// A limit that is reached now.
#[derive(Debug)]
struct Limited {
    kind: String,
    until: Option<Timestamp>,
    observed_at: Timestamp,
}

impl Alerts {
    pub(super) fn load(records: Vec<QuotaAlertRecord>) -> Self {
        Self {
            told: records
                .into_iter()
                .map(|record| ((record.instance, record.kind.clone()), record))
                .collect(),
        }
    }

    pub(super) fn forget(&mut self, account: InstanceId) {
        self.told.retain(|(told, _), _| *told != account);
    }

    /// The accounts with a limit told and not yet back.
    pub(super) fn open(&self) -> Vec<InstanceId> {
        let mut open: Vec<InstanceId> = self
            .told
            .values()
            .filter(|record| record.restored_at.is_none())
            .map(|record| record.instance)
            .collect();
        open.dedup();
        open
    }

    /// When the next of the limits told ends, after `now`. Those of Claude's end with the readings
    /// `crate::team` keeps.
    pub(super) fn next_end(&self, now: Timestamp) -> Option<Timestamp> {
        self.told
            .values()
            .filter(|record| record.restored_at.is_none())
            .filter(|record| !whose(&record.kind).0.is_claude())
            .filter_map(|record| record.until)
            .filter(|until| *until > now)
            .min()
    }

    /// What `windows`, the usage of the account's Claude now, mean against what was told. The
    /// caller keeps the records before it tells anyone: a crash in between loses a notification
    /// rather than repeating one.
    pub(super) fn observe(
        &mut self,
        account: InstanceId,
        name: &str,
        windows: &[UsageWindow],
        now: Timestamp,
    ) -> Outcome {
        let limited: Vec<Limited> = windows
            .iter()
            .filter(|window| window.is_limited && is_alerted(&window.kind))
            .map(|window| Limited {
                kind: window.kind.clone(),
                until: Some(window.limited_until),
                observed_at: window.observed_at,
            })
            .collect();
        self.compare(Provider::Claude, account, name, &limited, |_| true, now)
    }

    /// The same of what the account's Codex said last; `None` while nothing is known of it, as
    /// when nobody or somebody else is signed in: what was told before ends unsaid then.
    pub(super) fn observe_codex(
        &mut self,
        account: InstanceId,
        name: &str,
        quota: Option<&CodexQuota>,
        now: Timestamp,
    ) -> Outcome {
        let limited = quota.map(|quota| self.limits_of(account, quota, now));
        let mut outcome = self.compare(
            Provider::Codex,
            account,
            name,
            &limited.unwrap_or_default(),
            |_| true,
            now,
        );
        if quota.is_none() {
            outcome.alerts.clear();
        }
        outcome
    }

    /// The same of one of the account's agents that are kept the general way; `status` is `None`
    /// for one the account does not have.
    pub(super) fn observe_provider(
        &mut self,
        provider: Provider,
        account: InstanceId,
        name: &str,
        (status, quota): (Option<&ProviderStatus>, Option<&ProviderQuota>),
        now: Timestamp,
    ) -> Outcome {
        if status.is_some_and(is_silent) {
            return Outcome::default();
        }
        // What a key uses is paid for.
        let has_quota =
            |status: &ProviderStatus| matches!(status.sign_in, ProviderSignIn::Account { .. });
        let quota = quota.filter(|_| status.is_some_and(has_quota));
        let limited = quota.map(|quota| self.shared_limits_of(account, quota, now));
        let limited = limited.unwrap_or_default();
        let is_over = |record: &QuotaAlertRecord| {
            let is_past = record.until.is_some_and(|until| until <= now);
            is_past || quota.is_none_or(|quota| tells_of(quota, &record.kind))
        };
        let mut outcome = self.compare(provider, account, name, &limited, is_over, now);
        if quota.is_none() {
            outcome.alerts.clear();
        }
        outcome
    }

    /// The limits that hold by `quota`, which may have been read long ago.
    fn limits_of(&self, account: InstanceId, quota: &CodexQuota, now: Timestamp) -> Vec<Limited> {
        let observed_at = quota.read_at.unwrap_or(now);
        let mut limited = Vec::new();
        if quota.is_workspace_limit {
            limited.push(Limited {
                kind: CODEX_WORKSPACE.to_owned(),
                until: None,
                observed_at,
            });
        }
        let is_full = |window: &&CodexQuotaWindow| quota.is_reached && window.percent >= 100;
        for window in quota.windows.iter().filter(is_full) {
            let kind = codex_kind(window.kind).to_owned();
            let told = self.told_of(account, &kind);
            if quota.is_workspace_limit && told.is_none() {
                // That one is what was reached.
                continue;
            }
            // One that does not say when it ends is over by then, or is the one already told.
            let until = window.resets_at.or(told.and_then(|record| record.until));
            let Some(until) = until.filter(|until| *until > now) else {
                continue;
            };
            hold(&mut limited, kind, Some(until), observed_at);
        }
        limited
    }

    /// The same of limits that some models share. One that says no end is told without it, and
    /// holds until a later reading has room.
    fn shared_limits_of(
        &self,
        account: InstanceId,
        quota: &ProviderQuota,
        now: Timestamp,
    ) -> Vec<Limited> {
        let observed_at = quota.read_at.unwrap_or(now);
        let mut limited = Vec::new();
        for group in quota.groups.iter().filter(|group| group.is_reached) {
            for window in group.windows.iter().filter(|window| window.percent >= 100) {
                let Some(kind) = shared_kind(quota.provider, &group.id, window.kind) else {
                    continue;
                };
                let told = self.told_of(account, &kind);
                let until = window.resets_at.or(told.and_then(|record| record.until));
                let is_past = until.is_some_and(|until| until <= now);
                // Read after the end that was told, it goes on without one.
                let goes_on = window.resets_at.is_none() && until < Some(observed_at);
                if !is_past || goes_on {
                    let until = until.filter(|_| !is_past);
                    hold(&mut limited, kind, until, observed_at);
                }
            }
        }
        limited
    }

    /// What was told of the limit `kind`, while it is not back.
    fn told_of(&self, account: InstanceId, kind: &str) -> Option<&QuotaAlertRecord> {
        let told = self.told.get(&(account, kind.to_owned()));
        told.filter(|record| record.restored_at.is_none())
    }

    /// Of `provider`'s limits in the account `limited` are all that are known to hold now; one
    /// told before and not among them is back where `is_over`.
    fn compare(
        &mut self,
        provider: Provider,
        account: InstanceId,
        name: &str,
        limited: &[Limited],
        is_over: impl Fn(&QuotaAlertRecord) -> bool,
        now: Timestamp,
    ) -> Outcome {
        let mut outcome = Outcome::default();
        for Limited {
            kind,
            until,
            observed_at,
        } in limited
        {
            let key = (account, kind.clone());
            match self.told.get_mut(&key) {
                Some(record) if record.restored_at.is_none() => {
                    if record.until != *until {
                        record.until = *until;
                        outcome.records.push(record.clone());
                    }
                }
                _ => {
                    let record = QuotaAlertRecord {
                        instance: account,
                        kind: kind.clone(),
                        reached_at: now,
                        until: *until,
                        restored_at: None,
                    };
                    if *observed_at + FRESH >= now {
                        outcome.alerts.push(QuotaAlert {
                            account,
                            name: name.to_owned(),
                            kind: kind.clone(),
                            event: until.map_or(AlertEvent::ReachedUndated, |until| {
                                AlertEvent::Reached { until }
                            }),
                        });
                    }
                    outcome.records.push(record.clone());
                    self.told.insert(key, record);
                }
            }
        }
        for ((told, kind), record) in &mut self.told {
            let is_looked_at = *told == account && whose(kind).0 == provider;
            let is_still = limited.iter().any(|limit| limit.kind == *kind);
            if !is_looked_at || record.restored_at.is_some() || is_still || !is_over(record) {
                continue;
            }
            record.restored_at = Some(now);
            outcome.records.push(record.clone());
            outcome.alerts.push(QuotaAlert {
                account,
                name: name.to_owned(),
                kind: kind.clone(),
                event: AlertEvent::Restored,
            });
        }
        outcome
    }
}

/// Whether nothing is told of the agent's limits now, and what was told stands: nobody looked yet
/// how it stands, or its provider switched it off, and then nothing is back.
fn is_silent(status: &ProviderStatus) -> bool {
    let is_unread = matches!(
        status.sign_in,
        ProviderSignIn::Unread | ProviderSignIn::Unknown
    );
    is_unread || matches!(status.problem, Some(ProviderProblem::Suspended { .. }))
}

/// Whether `quota` says anything of the window `kind`, full or not.
fn tells_of(quota: &ProviderQuota, kind: &str) -> bool {
    let is_it = |group: &ProviderQuotaGroup, window: &ProviderQuotaWindow| {
        shared_kind(quota.provider, &group.id, window.kind).as_deref() == Some(kind)
    };
    let mut groups = quota.groups.iter();
    groups.any(|group| group.windows.iter().any(|window| is_it(group, window)))
}

/// Adds the limit `kind`, which of two by that name lasts until the later one ends.
fn hold(
    limited: &mut Vec<Limited>,
    kind: String,
    until: Option<Timestamp>,
    observed_at: Timestamp,
) {
    if let Some(same) = limited.iter_mut().find(|limit| limit.kind == kind) {
        same.until = same.until.zip(until).map(|(one, other)| one.max(other));
        return;
    }
    limited.push(Limited {
        kind,
        until,
        observed_at,
    });
}

/// Windows the phones hear of: the subscription's, by Claude Code's plain names.
fn is_alerted(kind: &str) -> bool {
    is_quota_kind(kind) && QuotaSpan::of_kind(kind) != QuotaSpan::Unknown
}

#[cfg(test)]
#[path = "alerts_tests.rs"]
mod tests;
