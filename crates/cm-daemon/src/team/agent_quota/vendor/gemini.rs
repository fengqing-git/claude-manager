//! Gemini CLI's Code Assist quota (QUOTAS 9.6): its Google sign-in in `.gemini/oauth_creds.json`;
//! `loadCodeAssist` names the project, `retrieveUserQuota` gives a daily bucket per model, kept
//! per family at its lowest remaining fraction.

use std::collections::BTreeMap;
use std::path::PathBuf;

use jiff::Timestamp;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde_json::Value;

use super::super::window::{Failure, Snapshot, Window, time_of};
use super::credential::{self, Expiry, Token};
use super::http::{self, JSON, Request};
use super::{Place, Vendor};

pub(super) const HOSTS: &[&str] = &["cloudcode-pa.googleapis.com"];
const LOAD: &str = "https://cloudcode-pa.googleapis.com/v1internal:loadCodeAssist";
const QUOTA: &str = "https://cloudcode-pa.googleapis.com/v1internal:retrieveUserQuota";
const LOAD_BODY: &[u8] = br#"{"metadata":{"ideType":"GEMINI_CLI","pluginType":"GEMINI"}}"#;
const DAY_MINUTES: u32 = 1440;
const FAMILIES: [&str; 3] = ["Pro", "Flash", "Flash Lite"];
const MAX_PROJECT_CHARS: usize = 256;

/// `<GEMINI_CLI_HOME or home>/.gemini/oauth_creds.json`.
pub(super) fn credential_path(place: &Place) -> PathBuf {
    credential::folder(place, "GEMINI_CLI_HOME")
        .unwrap_or_else(|| place.home.clone())
        .join(".gemini")
        .join("oauth_creds.json")
}

pub(super) async fn read(place: &Place) -> Result<Snapshot, Failure> {
    let token = Token::read(credential_path(place), Expiry::ExpiryDate).await?;
    let headers = http::headers([
        (AUTHORIZATION, http::bearer(&token.access)?),
        (CONTENT_TYPE, JSON),
    ]);
    let load = http::send(
        Vendor::Gemini,
        place,
        Request::post(place.url(LOAD)?, headers.clone(), LOAD_BODY.to_vec()),
    )
    .await?;
    let answer = http::send(
        Vendor::Gemini,
        place,
        Request::post(place.url(QUOTA)?, headers, quota_body(project(&load.body))),
    )
    .await?;
    super::snapshot(answer.observed_at, windows(&answer.body))
}

/// `cloudaicompanionProject`: a string, or an object's `id`.
pub(super) fn project(body: &Value) -> Option<String> {
    let project = body.get("cloudaicompanionProject")?;
    let id = match project {
        Value::String(id) => id,
        Value::Object(object) => object.get("id")?.as_str()?,
        _ => return None,
    };
    (!id.is_empty() && id.chars().count() <= MAX_PROJECT_CHARS).then(|| id.to_owned())
}

fn quota_body(project: Option<String>) -> Vec<u8> {
    match project {
        Some(project) => serde_json::json!({ "project": project })
            .to_string()
            .into_bytes(),
        None => b"{}".to_vec(),
    }
}

/// The family whose daily window limits `model_id`: `Pro`, `Flash`, `Flash Lite`, else the id.
pub(in crate::team) fn family(model_id: &str) -> String {
    let folded = model_id.to_lowercase();
    if folded.contains("flash-lite") {
        "Flash Lite".to_owned()
    } else if folded.contains("flash") {
        "Flash".to_owned()
    } else if folded.contains("pro") {
        "Pro".to_owned()
    } else {
        model_id.to_owned()
    }
}

/// One daily window per family: Pro, Flash, Flash Lite, then the rest by id.
pub(super) fn windows(body: &Value) -> Vec<Window> {
    let mut lowest: BTreeMap<(usize, String), (f64, Option<Timestamp>)> = BTreeMap::new();
    let buckets = body.get("buckets").and_then(Value::as_array);
    for bucket in buckets.into_iter().flatten() {
        let Some(remaining) = bucket.get("remainingFraction").and_then(Value::as_f64) else {
            continue;
        };
        let Some(model) = bucket.get("modelId").and_then(Value::as_str) else {
            continue;
        };
        let name = family(model);
        if name.is_empty() {
            continue;
        }
        let rank = FAMILIES
            .iter()
            .position(|known| *known == name)
            .unwrap_or(FAMILIES.len());
        let resets = bucket.get("resetTime").and_then(time_of);
        lowest
            .entry((rank, name))
            .and_modify(|kept| {
                if remaining < kept.0 {
                    *kept = (remaining, resets);
                }
            })
            .or_insert((remaining, resets));
    }
    lowest
        .into_iter()
        .map(|((_, name), (remaining, resets))| {
            Window::new(
                Some(DAY_MINUTES),
                Some(&name),
                (1.0 - remaining) * 100.0,
                resets,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn families_keep_their_lowest_fraction_in_family_order() {
        let body = json!({"buckets": [
            {"modelId": "gemini-3-pro", "remainingFraction": 0.8, "resetTime": "2026-11-12T00:00:00Z"},
            {"modelId": "gemini-3-pro-preview", "remainingFraction": 0.6, "resetTime": "2026-11-12T00:00:00Z"},
            {"modelId": "gemini-3-flash", "remainingFraction": 1.0, "resetTime": "2026-11-12T00:00:00Z"},
            {"modelId": "gemini-3-flash-lite", "remainingFraction": 0.95},
            {"modelId": "imagen-4", "remainingFraction": 0.5},
            {"modelId": "gemini-2-pro", "remainingFraction": "0.1"},
            {"remainingFraction": 0.0}
        ]});
        let windows = windows(&body);
        let reset = "2026-11-12T00:00:00Z".parse::<Timestamp>().ok();
        let expected = [
            ("Pro", 40.0, reset),
            ("Flash", 0.0, reset),
            ("Flash Lite", 5.0, None),
            ("imagen-4", 50.0, None),
        ];
        assert_eq!(windows.len(), expected.len());
        for (window, (name, used, resets)) in windows.iter().zip(expected) {
            assert_eq!(window.name.as_deref(), Some(name));
            assert_eq!(window.minutes, Some(1440));
            assert!(
                (window.used_percent - used).abs() < 1e-9,
                "{name}: {}",
                window.used_percent
            );
            assert_eq!(window.resets_at, resets);
        }
        assert_eq!(windows[2].kind(), "day_flash_lite");
    }

    #[test]
    fn the_project_is_a_string_or_an_objects_id() {
        assert_eq!(
            project(&json!({"cloudaicompanionProject": {"id": "proj-123"}})).as_deref(),
            Some("proj-123")
        );
        assert_eq!(
            project(&json!({"cloudaicompanionProject": "proj-9"})).as_deref(),
            Some("proj-9")
        );
        assert_eq!(project(&json!({"cloudaicompanionProject": ""})), None);
        assert_eq!(project(&json!({"cloudaicompanionProject": 5})), None);
        assert_eq!(project(&json!({})), None);
        assert_eq!(quota_body(None), b"{}");
        assert_eq!(
            quota_body(Some("p\"1".into())),
            br#"{"project":"p\"1"}"#.to_vec()
        );
    }
}
