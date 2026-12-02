//! Kimi Code's usage (QUOTAS 9.5): its token in `credentials/kimi-code.json`, asked of
//! `api.kimi.com` only (a `KIMI_CODE_BASE_URL` override is never used with it). The current
//! answer has `usages.limit_5h`, `limit_7d` and a month; the legacy one `limits[]` and `usage`.

use std::path::PathBuf;

use reqwest::header::{ACCEPT, AUTHORIZATION};
use serde_json::Value;

use super::super::window::{Failure, Snapshot, Window, number_of, time_of};
use super::credential::{self, Expiry, Token};
use super::http::{self, JSON, Request};
use super::{Place, Vendor, pick};

pub(super) const HOSTS: &[&str] = &["api.kimi.com"];
const USAGES: &str = "https://api.kimi.com/coding/v1/usages";
const FIVE_HOURS: u32 = 300;
const WEEK: u32 = 10_080;
const MONTH: u32 = 43_200;
/// Longer windows are taken for nonsense.
const MAX_MINUTES: f64 = 366.0 * 1440.0;
const RESET_KEYS: [&str; 4] = ["resetTime", "reset_time", "resetAt", "reset_at"];

/// `$KIMI_CODE_HOME/credentials/kimi-code.json`, else `~/.kimi-code/…`, else the legacy
/// `~/.kimi/…`: the first that is there. Blocking.
pub(super) fn credential_path(place: &Place) -> Option<PathBuf> {
    first_file(candidates(place))
}

fn candidates(place: &Place) -> Vec<PathBuf> {
    [
        credential::folder(place, "KIMI_CODE_HOME"),
        Some(place.home.join(".kimi-code")),
        Some(place.home.join(".kimi")),
    ]
    .into_iter()
    .flatten()
    .map(|folder| folder.join("credentials").join("kimi-code.json"))
    .collect()
}

fn first_file(paths: Vec<PathBuf>) -> Option<PathBuf> {
    paths.into_iter().find(|path| path.is_file())
}

pub(super) async fn read(place: &Place) -> Result<Snapshot, Failure> {
    let candidates = candidates(place);
    let path = tokio::task::spawn_blocking(move || first_file(candidates))
        .await
        .map_err(|_| Failure::Failed)?
        .ok_or(Failure::Missing)?;
    let token = Token::read(path, Expiry::ExpiresAt).await?;
    let headers = http::headers([
        (ACCEPT, JSON),
        (AUTHORIZATION, http::bearer(&token.access)?),
    ]);
    let answer = http::send(
        Vendor::Kimi,
        place,
        Request::get(place.url(USAGES)?, headers),
    )
    .await?;
    super::snapshot(answer.observed_at, windows(&answer.body))
}

fn reset(object: &Value) -> Option<jiff::Timestamp> {
    pick(object, &RESET_KEYS).and_then(time_of)
}

/// `used / limit × 100`, with `used = limit − remaining` when `used` is missing.
fn counts(object: &Value) -> Option<f64> {
    let limit = object.get("limit").and_then(number_of)?;
    if limit <= 0.0 {
        return None;
    }
    let used = match object.get("used").and_then(number_of) {
        Some(used) => used,
        None => limit - object.get("remaining").and_then(number_of)?,
    };
    Some(used / limit * 100.0)
}

fn ratio_window(object: Option<&Value>, minutes: u32) -> Option<Window> {
    let object = object?;
    let ratio = object.get("used_ratio").and_then(number_of)?;
    Some(Window::new(
        Some(minutes),
        None,
        ratio * 100.0,
        reset(object),
    ))
}

pub(super) fn windows(body: &Value) -> Vec<Window> {
    if let Some(usages) = body.get("usages").filter(|usages| usages.is_object()) {
        let mut windows: Vec<Window> = [("limit_5h", FIVE_HOURS), ("limit_7d", WEEK)]
            .into_iter()
            .filter_map(|(key, minutes)| ratio_window(usages.get(key), minutes))
            .collect();
        windows.extend(
            ["limit_month_total", "limit_month"]
                .into_iter()
                .find_map(|key| ratio_window(usages.get(key), MONTH)),
        );
        if !windows.is_empty() {
            return windows;
        }
    }
    let mut windows = Vec::new();
    let limits = body.get("limits").and_then(Value::as_array);
    for item in limits.into_iter().flatten() {
        let (Some(window), Some(detail)) = (item.get("window"), item.get("detail")) else {
            continue;
        };
        let unit = match window.get("timeUnit").and_then(Value::as_str) {
            Some("TIME_UNIT_MINUTE") => 1.0,
            Some("TIME_UNIT_HOUR") => 60.0,
            Some("TIME_UNIT_DAY") => 1440.0,
            Some("TIME_UNIT_WEEK") => f64::from(WEEK),
            _ => continue,
        };
        let (Some(duration), Some(used)) =
            (window.get("duration").and_then(number_of), counts(detail))
        else {
            continue;
        };
        let minutes = (duration * unit).trunc();
        if !(1.0..=MAX_MINUTES).contains(&minutes) {
            continue;
        }
        // Bounded above, so the cast cannot truncate.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let minutes = match minutes as u32 {
            290..=310 => FIVE_HOURS,
            10_000..=10_160 => WEEK,
            minutes => minutes,
        };
        windows.push(Window::new(Some(minutes), None, used, reset(detail)));
    }
    if !windows.iter().any(|window| window.minutes == Some(WEEK))
        && let Some(usage) = body.get("usage")
        && let Some(used) = counts(usage)
    {
        windows.push(Window::new(Some(WEEK), None, used, reset(usage)));
    }
    windows
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use serde_json::json;

    use super::*;

    fn summary(windows: &[Window]) -> Vec<(Option<u32>, f64, Option<Timestamp>)> {
        windows
            .iter()
            .map(|window| (window.minutes, window.used_percent, window.resets_at))
            .collect()
    }

    fn at(text: &str) -> Option<Timestamp> {
        text.parse().ok()
    }

    #[test]
    fn the_current_shape_gives_five_hours_a_week_and_the_first_month() {
        let body = json!({"usages": {
            "limit_5h": {"used_ratio": 0.25, "reset_time": "2026-11-10T22:00:00Z"},
            "limit_7d": {"used_ratio": 0.5, "reset_time": "2026-11-12T00:00:00Z"},
            "limit_month_total": {"used_ratio": 0.125, "reset_time": "2026-12-01T00:00:00Z"},
            "limit_month": {"used_ratio": 0.9}
        }});
        assert_eq!(
            summary(&windows(&body)),
            [
                (Some(300), 25.0, at("2026-11-10T22:00:00Z")),
                (Some(10_080), 50.0, at("2026-11-12T00:00:00Z")),
                (Some(43_200), 12.5, at("2026-12-01T00:00:00Z")),
            ]
        );
        let month =
            json!({"usages": {"limit_month": {"used_ratio": "0.9", "resetAt": 1_796_083_200}}});
        assert_eq!(
            summary(&windows(&month)),
            [(
                Some(43_200),
                90.0,
                Timestamp::from_second(1_796_083_200).ok()
            )]
        );
    }

    #[test]
    fn the_legacy_shape_counts_limits_and_falls_back_to_usage_for_the_week() {
        let body = json!({
            "limits": [
                {"window": {"duration": "300", "timeUnit": "TIME_UNIT_MINUTE"},
                 "detail": {"limit": "200", "remaining": "150", "resetTime": "2026-11-10T22:00:00Z"}},
                {"window": {"duration": 1, "timeUnit": "TIME_UNIT_DAY"},
                 "detail": {"limit": 100, "used": 10}},
                {"window": {"duration": 2, "timeUnit": "TIME_UNIT_FORTNIGHT"},
                 "detail": {"limit": 100, "used": 10}},
                {"window": {"duration": 1, "timeUnit": "TIME_UNIT_HOUR"},
                 "detail": {"limit": 0, "used": 10}}
            ],
            "usage": {"limit": "2048", "used": "512", "reset_at": "2026-11-12T00:00:00Z"}
        });
        assert_eq!(
            summary(&windows(&body)),
            [
                (Some(300), 25.0, at("2026-11-10T22:00:00Z")),
                (Some(1440), 10.0, None),
                (Some(10_080), 25.0, at("2026-11-12T00:00:00Z")),
            ]
        );
        let weekly = json!({
            "limits": [{"window": {"duration": 1, "timeUnit": "TIME_UNIT_WEEK"}, "detail": {"limit": 10, "used": 1}}],
            "usage": {"limit": 10, "used": 9}
        });
        assert_eq!(summary(&windows(&weekly)), [(Some(10_080), 10.0, None)]);
        assert!(windows(&json!({"usages": {}})).is_empty());
        assert!(windows(&json!({"other": 1})).is_empty());
    }
}
