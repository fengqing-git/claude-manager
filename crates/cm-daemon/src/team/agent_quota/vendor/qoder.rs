//! Qoder's big-model credits (QUOTAS 9.9): asked of `qoder.com` (or `qoder.com.cn` for the China
//! edition) with the session the user's browser keeps for that site (`cookies`).

use reqwest::header::{ACCEPT, COOKIE, HeaderValue, ORIGIN, REFERER};
use secrecy::ExposeSecret;
use serde_json::Value;

use super::super::window::{Failure, Snapshot, Window, number_of, time_of};
use super::cookies::{self, Unlock};
use super::http::{self, JSON, Request};
use super::{Place, Vendor, pick};

/// Tried in this order: the international edition first.
pub(super) const SITES: [&str; 2] = ["qoder.com", "qoder.com.cn"];
const ENDPOINTS: [&str; 2] = [
    "https://qoder.com/api/v2/me/usages/big_model_credits",
    "https://qoder.com.cn/api/v2/me/usages/big_model_credits",
];
const ORIGINS: [&str; 2] = ["https://qoder.com", "https://qoder.com.cn"];
const REFERERS: [&str; 2] = ["https://qoder.com/", "https://qoder.com.cn/"];

/// `unlock` gives the browsers' cookie keys; macOS asks the user for each browser's keychain
/// item, which only ever happens here.
pub(super) async fn read(place: &Place, unlock: Box<dyn Unlock>) -> Result<Snapshot, Failure> {
    let home = place.home.clone();
    let session = tokio::task::spawn_blocking(move || cookies::session(&home, &SITES, &*unlock))
        .await
        .map_err(|_| Failure::Failed)?
        .ok_or(Failure::Missing)?;
    let site = session.site;
    let headers = http::headers([
        (
            COOKIE,
            http::secret(session.cookie.expose_secret().as_bytes())?,
        ),
        (ORIGIN, HeaderValue::from_static(ORIGINS[site])),
        (REFERER, HeaderValue::from_static(REFERERS[site])),
        (ACCEPT, JSON),
    ]);
    drop(session);
    let answer = http::send(
        Vendor::Qoder,
        place,
        Request::get(place.url(ENDPOINTS[site])?, headers),
    )
    .await?;
    super::snapshot(answer.observed_at, windows(&answer.body))
}

/// `totalQuota` and `sharedQuota` summed into one credits window: `used / limit`, else the
/// highest percentage given.
pub(super) fn windows(body: &Value) -> Vec<Window> {
    let mut used_total = 0.0;
    let mut limit_total = 0.0;
    let mut is_counted = false;
    let mut percents = Vec::new();
    for key in ["totalQuota", "sharedQuota"] {
        let Some(summary) = body
            .get(key)
            .and_then(|quota| quota.get("quotaSummary"))
            .filter(|summary| summary.is_object())
        else {
            continue;
        };
        let used = pick(summary, &["usedValue", "used_value"]).and_then(number_of);
        let limit = pick(summary, &["limitValue", "limit_value"]).and_then(number_of);
        match (used, limit) {
            (Some(used), Some(limit)) if limit > 0.0 => {
                used_total += used;
                limit_total += limit;
                is_counted = true;
            }
            _ => percents.extend(
                pick(summary, &["usagePercentage", "usage_percentage"]).and_then(number_of),
            ),
        }
    }
    let resets = pick(body, &["nextResetAt", "next_reset_at"]).and_then(time_of);
    let used = if is_counted {
        Some(used_total / limit_total * 100.0)
    } else {
        percents.into_iter().reduce(f64::max)
    };
    used.map(|used| Window::new(None, None, used, resets))
        .into_iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use serde_json::json;

    use super::*;

    #[test]
    fn totals_are_summed_into_one_credits_window() {
        let body = json!({
            "totalQuota": {"quotaSummary": {"usedValue": 30, "limitValue": 100}},
            "sharedQuota": {"quotaSummary": {"used_value": "20", "limit_value": "100"}},
            "next_reset_at": "2026-12-01T00:00:00+08:00"
        });
        let windows = windows(&body);
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].minutes, None);
        assert_eq!(windows[0].kind(), "credits");
        assert!((windows[0].used_percent - 25.0).abs() < 1e-9);
        assert_eq!(
            windows[0].resets_at,
            Timestamp::from_millisecond(1_796_054_400_000).ok()
        );
    }

    #[test]
    fn a_percentage_stands_in_when_nothing_is_counted() {
        let body = json!({
            "totalQuota": {"quotaSummary": {"usagePercentage": 42}},
            "sharedQuota": {"quotaSummary": {"usage_percentage": "17", "limitValue": 0}},
            "nextResetAt": 1_796_000_000
        });
        let windows = windows(&body);
        assert_eq!(windows.len(), 1);
        assert!((windows[0].used_percent - 42.0).abs() < 1e-9);
        assert_eq!(
            windows[0].resets_at,
            Timestamp::from_second(1_796_000_000).ok()
        );
        assert!(super::windows(&json!({"totalQuota": {}})).is_empty());
    }
}
