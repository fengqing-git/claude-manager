//! How much of their usage the accounts and the agents on this computer have left, as they last
//! said (`docs/delegation.md`〈額度〉).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// From this share of the 5-hour window used, an account is close to its limit.
pub const NEARLY_FULL_FIVE_HOUR_PERCENT: u8 = 90;
/// From this share of the weekly window used, an account is close to its limit.
pub const NEARLY_FULL_WEEKLY_PERCENT: u8 = 95;

/// One of the usage windows a Claude subscription has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuotaWindow {
    /// The 5-hour session window: it resets within hours.
    FiveHour,
    /// A weekly window (all models, or one model's).
    Weekly,
}

/// Where a usage reading came from (`docs/delegation.md`〈本機 agent 的額度〉).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuotaSource {
    /// A Claude Code's own report: its runs' `rate_limit_event` lines, or `/usage`.
    ClaudeCode,
    /// Codex's own session records on this computer.
    CodexRecords,
    /// The agent's own command or protocol: `codex app-server`, `agy -p /usage`.
    AgentCommand,
    /// The agent's vendor, asked with the sign-in the agent keeps on this computer.
    Vendor,
}

/// What an account's Claude Code, or an agent, last said about one window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamQuotaReading {
    /// A window of a day or less counts as a 5-hour one; a longer one (a week, a month, a pool of
    /// credits) as a weekly one.
    pub window: TeamQuotaWindow,
    /// The window's length in minutes (300, 1440, 10080, 43200…), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub minutes: Option<u32>,
    /// What the window covers when it is not all of the usage: a model or model family
    /// (`Fable`, `Opus`, `Pro`, `Flash`), as the vendor names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub source: Option<TeamQuotaSource>,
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
    /// An agent's window of a week or longer at its limit, read over an hour ago, that its
    /// source failed to read again since (a sign-in that ended, say): still shown, with its
    /// `observedAt`, but it no longer keeps the agent from tasks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_stale: bool,
    pub observed_at: Timestamp,
    /// When it runs out at the rate its recent readings rise, if before it resets: only from
    /// enough fresh readings of this window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub runs_out_at: Option<Timestamp>,
}

/// What an account's or agent's readings mean together.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TeamQuotaState {
    /// Room left, or nothing known yet.
    #[default]
    Available,
    /// Close to a limit.
    NearlyFull,
    /// A limit is reached.
    Limited,
}

/// Why a goal went from one lead to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamHandoverCause {
    /// Its lead reached a weekly limit.
    WeeklyLimit,
    /// Its lead reached a 5-hour limit.
    FiveHourLimit,
    /// Runs on it kept failing (network, Linux).
    Failures,
    /// Its Claude Code sign-in ended, or the account was turned off or removed.
    SignInEnded,
    /// The person paused its card.
    MemberHeld,
    /// Its card was removed.
    MemberRemoved,
    /// It cannot run now: its Linux does not start.
    Unavailable,
    /// Only in goals of before the crew.
    Rerouted,
    /// Only in goals of before the crew.
    Escalated,
    /// The record of its conversation grew too large to take up again, or so large that it was
    /// left ahead: a new one goes on.
    RecordTooLarge,
    /// The person had it go on in a new conversation.
    StartedAnew,
    /// Its lead had nearly used up a usage window: another lead card took over before the limit.
    NearlyFull,
    /// Its conversation has no record any more to take up again: a new one goes on.
    RecordMissing,
    /// Its lead reached another limit: its usage credits, an API balance or a quota is used up.
    UsageLimit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_round_trips_in_camel_case() {
        let reading = TeamQuotaReading {
            window: TeamQuotaWindow::Weekly,
            minutes: Some(10_080),
            name: None,
            source: Some(TeamQuotaSource::ClaudeCode),
            used_percent: Some(100),
            resets_at: Some(Timestamp::from_second(1_800_000_000).unwrap()),
            is_limited: true,
            is_stale: false,
            observed_at: Timestamp::from_second(1_799_000_000).unwrap(),
            runs_out_at: None,
        };
        let value = serde_json::to_value(&reading).unwrap();
        assert_eq!(value["window"], "weekly");
        assert_eq!(value["usedPercent"], 100);
        assert_eq!(value["isLimited"], true);
        assert_eq!(value["source"], "claude_code");
        assert!(value.get("name").is_none());
        assert!(value.get("isStale").is_none(), "left out unless stale");
        let back: TeamQuotaReading = serde_json::from_value(value).unwrap();
        assert_eq!(back, reading);
    }
}

#[cfg(test)]
mod reading_tests {
    use super::*;

    #[test]
    fn a_reading_from_before_minutes_names_and_sources_still_reads() {
        let old = serde_json::json!({
            "window": "five_hour",
            "usedPercent": 40,
            "observedAt": "2027-01-15T10:00:00Z",
        });
        let reading: TeamQuotaReading = serde_json::from_value(old).unwrap();
        assert!(!reading.is_stale);
        assert_eq!(reading.minutes, None);
        assert_eq!(reading.name, None);
        assert_eq!(reading.source, None);
        let named = serde_json::json!({
            "window": "five_hour",
            "minutes": 1440,
            "name": "Pro",
            "source": "vendor",
            "usedPercent": 12,
            "observedAt": "2027-01-15T10:00:00Z",
        });
        let reading: TeamQuotaReading = serde_json::from_value(named).unwrap();
        assert_eq!(reading.source, Some(TeamQuotaSource::Vendor));
        assert_eq!(reading.name.as_deref(), Some("Pro"));
    }
}
