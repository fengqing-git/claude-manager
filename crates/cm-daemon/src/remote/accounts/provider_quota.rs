//! What an account's agents that have no fields of their own used, as the phones read it: every
//! window of each group of models by a name of its own, and what they come to together.

use cm_proto::ProviderQuota;
use cm_remote::api::{AccountQuota, MAX_QUOTA_WINDOWS, QuotaSpan, QuotaState, QuotaWindow};
use jiff::Timestamp;

use super::alerts::shared_kind;
use super::codex::{UNDATED, is_nearly_full};

/// What `quota` comes to at `now`. A window counts until it starts afresh.
pub(super) fn quota_of(quota: &ProviderQuota, now: Timestamp) -> AccountQuota {
    let Some(read_at) = quota.read_at else {
        return AccountQuota::default();
    };
    let is_recent = read_at + UNDATED > now;
    let mut windows: Vec<QuotaWindow> = Vec::new();
    // A group's limit is reached, and none of its windows is the one.
    let mut is_nameless_limit = false;
    for group in &quota.groups {
        let is_full = group.windows.iter().any(|window| window.percent >= 100);
        is_nameless_limit |= group.is_reached && is_recent && !is_full;
        for window in &group.windows {
            if !window.resets_at.map_or(is_recent, |at| at > now) {
                continue;
            }
            let Some(kind) = shared_kind(quota.provider, &group.id, window.kind) else {
                continue;
            };
            let window = QuotaWindow {
                span: QuotaSpan::of_kind(&kind),
                kind,
                model: None,
                used_percent: Some(window.percent),
                resets_at: window.resets_at,
                is_limited: group.is_reached && window.percent >= 100,
                observed_at: read_at,
            };
            // A phone tells them apart by their names: of two that share one, the fuller counts.
            match windows.iter_mut().find(|other| other.kind == window.kind) {
                Some(other) if other.used_percent >= window.used_percent => {}
                Some(other) => *other = window,
                None => windows.push(window),
            }
        }
    }
    windows.truncate(MAX_QUOTA_WINDOWS);
    // One that does not say when it ends outlasts the others.
    let limited = windows
        .iter()
        .filter(|window| window.is_limited)
        .max_by_key(|window| (window.resets_at.is_none(), window.resets_at));
    // Of two nearly full, the weekly one decides: it lasts longer.
    let nearly_full = windows
        .iter()
        .filter(|window| is_nearly_full(window))
        .max_by_key(|window| (window.span == QuotaSpan::Weekly, window.used_percent));
    let (state, decides) = match (limited, nearly_full) {
        (Some(limited), _) => (QuotaState::Limited, Some(limited)),
        (None, _) if is_nameless_limit => (QuotaState::Limited, None),
        (None, Some(nearly_full)) => (QuotaState::NearlyFull, Some(nearly_full)),
        (None, None) if windows.is_empty() => (QuotaState::Unknown, None),
        (None, None) => (QuotaState::Available, None),
    };
    AccountQuota {
        state,
        window: decides.map(|window| window.kind.clone()),
        until: decides.and_then(|window| window.resets_at),
        windows,
    }
}

#[cfg(test)]
#[path = "provider_quota_tests.rs"]
mod tests;
