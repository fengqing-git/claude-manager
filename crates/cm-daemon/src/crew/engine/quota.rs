//! What workers say of their usage, as the crew's readings.

use cm_proto::chat::desktop::DesktopRateLimit;
use cm_proto::{TeamQuotaReading, TeamQuotaSource, TeamQuotaWindow};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::team::agent_quota::codex_server;
use crate::team::quota::Reading;
use crate::team::quota::book::window_of;

/// One window as Claude Code's `rate_limit_event` names it.
pub(super) fn of_claude(kind: &str, reading: &Reading) -> TeamQuotaReading {
    TeamQuotaReading {
        window: window_of(kind).unwrap_or(TeamQuotaWindow::Weekly),
        minutes: match kind {
            "five_hour" => Some(300),
            kind if kind.starts_with("seven_day") => Some(10_080),
            _ => None,
        },
        name: scope(kind),
        source: None,
        used_percent: reading.used_percent,
        resets_at: reading.resets_at,
        is_limited: reading.is_limited,
        is_stale: false,
        observed_at: reading.observed_at,
        runs_out_at: None,
    }
}

/// One window as a session of Claude Code reports it.
pub(super) fn of_session(limit: &DesktopRateLimit) -> TeamQuotaReading {
    // Clamped to 0–100 first, so the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let used = limit.percent_used.clamp(0.0, 100.0).round() as u8;
    let reading = Reading {
        used_percent: Some(used),
        resets_at: limit
            .resets_at
            .as_deref()
            .and_then(|at| at.parse::<Timestamp>().ok()),
        is_limited: used >= 100,
        observed_at: Timestamp::now(),
    };
    of_claude(&limit.kind, &reading)
}

/// The model a weekly window of Claude's covers (`seven_day_opus`: Opus).
fn scope(kind: &str) -> Option<String> {
    let family = kind.strip_prefix("seven_day_")?;
    ["opus", "sonnet", "haiku", "fable"]
        .contains(&family)
        .then(|| {
            let mut letters = family.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_uppercase().chain(letters).collect()
            })
        })
}

/// The windows of Codex's `account/rateLimits/updated`, when it names any.
pub(super) fn of_codex(rate_limits: &Value, now: Timestamp) -> Vec<TeamQuotaReading> {
    let Some(snapshot) = codex_server::snapshot_of(&json!({ "rateLimits": rate_limits }), now)
    else {
        return Vec::new();
    };
    snapshot
        .windows
        .iter()
        .map(|window| TeamQuotaReading {
            window: window.class(),
            minutes: window.minutes,
            name: window.name.clone(),
            source: Some(TeamQuotaSource::AgentCommand),
            used_percent: Some(window.percent()),
            resets_at: window.resets_at,
            is_limited: window.is_limited,
            is_stale: false,
            observed_at: snapshot.observed_at,
            runs_out_at: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claudes_windows_and_codexs_become_readings() {
        let now: Timestamp = "2026-12-01T02:00:00Z".parse().unwrap();
        let reading = Reading {
            used_percent: Some(91),
            resets_at: None,
            is_limited: false,
            observed_at: now,
        };
        let opus = of_claude("seven_day_opus", &reading);
        assert_eq!(opus.window, TeamQuotaWindow::Weekly);
        assert_eq!(opus.name.as_deref(), Some("Opus"));
        assert_eq!(of_claude("five_hour", &reading).minutes, Some(300));
        let codex = of_codex(
            &json!({
                "limitId": "codex",
                "primary": {"usedPercent": 40.0, "windowDurationMins": 300, "resetsAt": 1_796_200_000},
                "secondary": null,
            }),
            now,
        );
        assert_eq!(codex.len(), 1);
        assert_eq!(codex[0].used_percent, Some(40));
        assert!(of_codex(&json!({"primary": null}), now).is_empty());
    }
}
