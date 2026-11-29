//! How much of their Claude usage the accounts that take tasks have left, as their Claude Code
//! last said (`docs/delegation.md`〈額度與自動調度〉): the scheduler gives new tasks only to
//! accounts with room, waits for a 5-hour limit and hands work over on a weekly one.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// From this share of the 5-hour window used, an account takes no new tasks.
pub const NEARLY_FULL_FIVE_HOUR_PERCENT: u8 = 90;
/// From this share of the weekly window used, an account takes no new tasks.
pub const NEARLY_FULL_WEEKLY_PERCENT: u8 = 95;

/// One of the usage windows a Claude subscription has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuotaWindow {
    /// The 5-hour session window: it resets within hours, so its tasks wait for it.
    FiveHour,
    /// A weekly window (all models, or one model's): its tasks go to someone else.
    Weekly,
}

/// What an account's Claude Code last said about one window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamQuotaReading {
    pub window: TeamQuotaWindow,
    /// Share used, 0–100; absent when only "reached" or "not reached" was said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub used_percent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resets_at: Option<Timestamp>,
    /// The limit is reached: Claude refuses until it resets.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_limited: bool,
    pub observed_at: Timestamp,
}

/// Whether an account takes tasks, for its usage.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuotaState {
    /// Room left, or nothing known yet.
    #[default]
    Available,
    /// Close to a limit: it finishes what it has but takes nothing new.
    NearlyFull,
    /// A limit is reached until `until`.
    Limited,
}

/// The usage of one account that some main account lists: `team.quota` and its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamAccountQuota {
    pub helper: InstanceId,
    pub name: String,
    /// The 5-hour window first, then the weekly one; a window never read is left out.
    #[serde(default)]
    pub windows: Vec<TeamQuotaReading>,
    #[serde(default)]
    pub state: TeamQuotaState,
    /// With `limited` or `nearly_full`: the window that decides it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub window: Option<TeamQuotaWindow>,
    /// With `limited`: when it may work again; with `nearly_full`: when that window resets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub until: Option<Timestamp>,
}

/// Why a task went from one worker to another (`TeamReassigned::cause`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamHandoverCause {
    /// Its worker reached a weekly limit, so the scheduler gave the work to someone with room.
    WeeklyLimit,
    /// Its worker reached a 5-hour limit and the team (or role) switches on those too; 監工
    /// always does.
    FiveHourLimit,
    /// Runs on its worker failed `failures_before_switch` times in a row (network, Linux).
    Failures,
    /// Its worker's Claude Code sign-in ended, or the account was turned off or removed.
    SignInEnded,
    /// The person paused its worker (`teams.holdWorker`).
    MemberHeld,
    /// Its worker left the role (`teams.setMembers`).
    MemberRemoved,
    /// Its worker cannot run now: its Linux does not start, or the agent's program is gone.
    Unavailable,
    /// Its role had no member that could take it (none at all, none that fits it, or for a
    /// borrowed task none that can do its kind) for a while, so it was routed again
    /// (`docs/team-dispatch.md`).
    Rerouted,
    /// Its member was sent back twice: it went to another member of the role (escalation
    /// level 2).
    Escalated,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_round_trips_in_camel_case() {
        let quota = TeamAccountQuota {
            helper: InstanceId::generate(),
            name: "Ultra".to_owned(),
            windows: vec![TeamQuotaReading {
                window: TeamQuotaWindow::Weekly,
                used_percent: Some(100),
                resets_at: Some(Timestamp::from_second(1_800_000_000).unwrap()),
                is_limited: true,
                observed_at: Timestamp::from_second(1_799_000_000).unwrap(),
            }],
            state: TeamQuotaState::Limited,
            window: Some(TeamQuotaWindow::Weekly),
            until: Some(Timestamp::from_second(1_800_000_000).unwrap()),
        };
        let value = serde_json::to_value(&quota).unwrap();
        assert_eq!(value["state"], "limited");
        assert_eq!(value["window"], "weekly");
        assert_eq!(value["windows"][0]["usedPercent"], 100);
        assert_eq!(value["windows"][0]["isLimited"], true);
        let back: TeamAccountQuota = serde_json::from_value(value).unwrap();
        assert_eq!(back, quota);
    }
}
