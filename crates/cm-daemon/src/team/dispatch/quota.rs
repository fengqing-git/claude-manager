//! How much usage a worker has left as scoring counts it (`docs/team-dispatch.md`〈agent 的額度
//! 估計〉): an account from its readings, an agent from the usage limits it reached in the
//! last 7 days. A limit reached and not yet over is a rest, decided elsewhere; this number
//! only orders those who may work.

use std::collections::HashMap;

use cm_proto::{TeamQuotaBasis, TeamQuotaEstimate};
use cm_store::AgentLimitRecord;
use jiff::{SignedDuration, Timestamp};

use super::super::Team;
use super::super::quota::Standing;
use super::score::FULL;

/// Usage left when nothing is known.
pub(in crate::team) const UNKNOWN: u32 = 800;
/// What each limit in the last 7 days after the first takes off, and the least it leaves.
const PER_LIMIT: u32 = 150;
const FLOOR: u32 = 300;
/// For an hour after its latest limit reset, an agent counts at most this: resets are often
/// off.
const AFTER_RESET: u32 = 600;
const AFTER_RESET_FOR: SignedDuration = SignedDuration::from_hours(1);
/// When a limit did not say when it resets: as long as the agent rests for it.
const UNSAID_RESET: SignedDuration = SignedDuration::from_hours(2);
/// How far back limits count.
pub(in crate::team) const WEEK: SignedDuration = SignedDuration::from_hours(7 * 24);

/// Usage left, per mille, with what it rests on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Headroom {
    pub(in crate::team) permille: u32,
    pub(in crate::team) estimate: TeamQuotaEstimate,
}

impl Headroom {
    fn new(permille: u32, basis: TeamQuotaBasis) -> Self {
        Self {
            permille,
            estimate: TeamQuotaEstimate {
                left_percent: u8::try_from(permille.min(FULL) / 10).unwrap_or(100),
                basis,
                last_limit_at: None,
                resets_at: None,
                limits_this_week: 0,
            },
        }
    }

    pub(in crate::team) fn unknown() -> Self {
        Self::new(UNKNOWN, TeamQuotaBasis::Unknown)
    }

    pub(in crate::team) fn is_estimate(&self) -> bool {
        self.estimate.basis != TeamQuotaBasis::Reading
    }

    /// The fuller of its windows in tens of percent, as the order of tasks without a kind
    /// counts it.
    pub(in crate::team) fn used_tens(&self) -> u8 {
        u8::try_from((FULL - self.permille.min(FULL)) / 100).unwrap_or(10)
    }
}

/// An account's: 1000 less ten times the fullest window that has not reset.
pub(in crate::team) fn of_account(standing: Option<&Standing>, now: Timestamp) -> Headroom {
    let Some(standing) = standing.filter(|standing| {
        standing
            .windows
            .iter()
            .any(|reading| reading.used_percent.is_some())
    }) else {
        return Headroom::unknown();
    };
    let used = standing
        .windows
        .iter()
        .filter(|reading| reading.resets_at.is_none_or(|resets| resets > now))
        .filter_map(|reading| reading.used_percent)
        .max()
        .unwrap_or(0);
    Headroom::new(
        FULL.saturating_sub(10 * u32::from(used.min(100))),
        TeamQuotaBasis::Reading,
    )
}

/// An agent's, from `limits` (its own, any order).
pub(in crate::team) fn of_agent(limits: &[AgentLimitRecord], now: Timestamp) -> Headroom {
    let since = now.checked_sub(WEEK).unwrap_or(Timestamp::MIN);
    let recent: Vec<&AgentLimitRecord> = limits.iter().filter(|limit| limit.at >= since).collect();
    let Some(latest) = recent.iter().max_by_key(|limit| limit.at) else {
        return Headroom::unknown();
    };
    let count = u32::try_from(recent.len()).unwrap_or(u32::MAX);
    let mut permille = UNKNOWN
        .saturating_sub(PER_LIMIT.saturating_mul(count - 1))
        .max(FLOOR);
    let reset = latest.resets_at.unwrap_or(latest.at + UNSAID_RESET);
    if now < reset + AFTER_RESET_FOR {
        permille = permille.min(AFTER_RESET);
    }
    let mut headroom = Headroom::new(permille, TeamQuotaBasis::RecentLimits);
    headroom.estimate.last_limit_at = Some(latest.at);
    headroom.estimate.resets_at = latest.resets_at;
    headroom.estimate.limits_this_week = count;
    headroom
}

/// Every agent's, from every limit of the last 7 days.
pub(in crate::team) fn of_agents(
    limits: &[AgentLimitRecord],
    now: Timestamp,
) -> HashMap<String, Headroom> {
    let mut by_agent: HashMap<&str, Vec<AgentLimitRecord>> = HashMap::new();
    for limit in limits {
        by_agent
            .entry(limit.agent.as_str())
            .or_default()
            .push(limit.clone());
    }
    by_agent
        .into_iter()
        .map(|(agent, limits)| (agent.to_owned(), of_agent(&limits, now)))
        .collect()
}

impl Team {
    /// Keeps that agent `agent` reached a usage limit at `at`, resetting at `resets_at` when
    /// its message said; only the times and the window, never its words.
    pub(in crate::team) async fn record_agent_limit(
        &self,
        agent: &str,
        at: Timestamp,
        resets_at: Option<Timestamp>,
        window: Option<cm_proto::TeamQuotaWindow>,
    ) {
        let record = AgentLimitRecord {
            agent: agent.to_owned(),
            at,
            resets_at,
            window: window.map(|window| crate::teams::convert::word(&window)),
        };
        if let Err(error) = self
            .store
            .call(move |store| store.record_agent_limit(&record))
            .await
        {
            tracing::warn!(agent, code = %error.code, "could not keep an agent's usage limit");
        }
    }

    /// The agents' usage limits of the last 7 days, as estimates; none when they cannot be
    /// read.
    pub(in crate::team) async fn agent_headroom(
        &self,
        now: Timestamp,
    ) -> HashMap<String, Headroom> {
        let since = now.checked_sub(WEEK).unwrap_or(Timestamp::MIN);
        match self
            .store
            .call(move |store| store.agent_limits(since))
            .await
        {
            Ok(limits) => of_agents(&limits, now),
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the agents' usage limits");
                HashMap::new()
            }
        }
    }
}
