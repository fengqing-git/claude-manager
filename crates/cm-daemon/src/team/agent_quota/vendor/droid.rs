//! Factory Droid's limits (QUOTAS 9.7): its API key, `FACTORY_API_KEY` from the agent's
//! environment, else that one line of `~/.factory/.env`. `~/.factory/settings.json` holds the
//! user's own provider keys and is never read.

use std::path::Path;

use jiff::{SignedDuration, Timestamp};
use reqwest::header::{ACCEPT, AUTHORIZATION};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;

use super::super::window::{Failure, Fingerprint, Snapshot, Window, number_of, time_of};
use super::credential::{self, MAX_FILE_BYTES};
use super::http::{self, JSON, Request};
use super::{Place, Vendor};

pub(super) const HOSTS: &[&str] = &["api.factory.ai"];
const LIMITS: &str = "https://api.factory.ai/api/billing/limits";
const VARIABLE: &str = "FACTORY_API_KEY";
const POOLS: [(&str, Option<&str>); 2] = [("standard", None), ("core", Some("Core"))];
const WINDOWS: [(&str, u32); 3] = [("fiveHour", 300), ("weekly", 10_080), ("monthly", 43_200)];

fn key_from_environment(place: &Place) -> Option<SecretString> {
    place
        .var(VARIABLE)
        .map(|key| SecretString::from(key.to_owned()))
}

/// The key in `<home>/.factory/.env`. Blocking.
fn key_from_file(home: &Path) -> Result<Option<SecretString>, Failure> {
    let path = home.join(".factory").join(".env");
    let Some(bytes) = credential::read_small(&path, MAX_FILE_BYTES)? else {
        return Ok(None);
    };
    Ok(key_from_env_file(&bytes))
}

pub(super) fn fingerprint(place: &Place) -> Option<Fingerprint> {
    let key = match key_from_environment(place) {
        Some(key) => key,
        None => key_from_file(&place.home).ok()??,
    };
    Some(Fingerprint::of(key.expose_secret().as_bytes()))
}

/// The `FACTORY_API_KEY=` line (an `export ` prefix and matching quotes allowed); no other line
/// is decoded.
pub(super) fn key_from_env_file(bytes: &[u8]) -> Option<SecretString> {
    let prefix = format!("{VARIABLE}=");
    for line in bytes.split(|byte| *byte == b'\n' || *byte == b'\r') {
        let line = line.trim_ascii();
        let line = line
            .strip_prefix(b"export ")
            .map_or(line, <[u8]>::trim_ascii);
        let Some(value) = line.strip_prefix(prefix.as_bytes()) else {
            continue;
        };
        let mut value = value.trim_ascii();
        if let [first @ (b'"' | b'\''), inner @ .., last] = value
            && first == last
        {
            value = inner;
        }
        let value = std::str::from_utf8(value).ok()?;
        return (!value.is_empty()).then(|| SecretString::from(value.to_owned()));
    }
    None
}

pub(super) async fn read(place: &Place) -> Result<Snapshot, Failure> {
    let key = match key_from_environment(place) {
        Some(key) => key,
        None => {
            let home = place.home.clone();
            tokio::task::spawn_blocking(move || key_from_file(&home))
                .await
                .map_err(|_| Failure::Failed)??
                .ok_or(Failure::Missing)?
        }
    };
    let headers = http::headers([(ACCEPT, JSON), (AUTHORIZATION, http::bearer(&key)?)]);
    drop(key);
    let answer = http::send(
        Vendor::Droid,
        place,
        Request::get(place.url(LIMITS)?, headers),
    )
    .await?;
    super::snapshot(
        answer.observed_at,
        windows(&answer.body, answer.observed_at),
    )
}

/// The standard pool, then `Core`; each window resets `secondsRemaining` after `now`, else at
/// `windowEnd`, and one whose end already passed is at 0 %.
pub(super) fn windows(body: &Value, now: Timestamp) -> Vec<Window> {
    let mut windows = Vec::new();
    let Some(limits) = body.get("limits") else {
        return windows;
    };
    for (pool, name) in POOLS {
        let Some(pool) = limits.get(pool).filter(|pool| pool.is_object()) else {
            continue;
        };
        for (key, minutes) in WINDOWS {
            let Some(window) = pool.get(key) else {
                continue;
            };
            let Some(used) = window.get("usedPercent").and_then(number_of) else {
                continue;
            };
            let end = window.get("windowEnd").and_then(time_of);
            let (used, resets) = match window.get("secondsRemaining").and_then(number_of) {
                Some(remaining) => (used, after(now, remaining)),
                None => match end {
                    Some(end) if end <= now => (0.0, None),
                    end => (used, end),
                },
            };
            windows.push(Window::new(Some(minutes), name, used, resets));
        }
    }
    windows
}

fn after(now: Timestamp, seconds: f64) -> Option<Timestamp> {
    let duration = SignedDuration::try_from_secs_f64(seconds).ok()?;
    now.checked_add(duration).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_key_line_is_found_with_export_and_quotes() {
        let key = |text: &str| {
            key_from_env_file(text.as_bytes()).map(|key| key.expose_secret().to_owned())
        };
        assert_eq!(
            key("# comment\nOTHER=1\nexport FACTORY_API_KEY=\"fk-abc\"\n").as_deref(),
            Some("fk-abc")
        );
        assert_eq!(key("FACTORY_API_KEY=fk-plain").as_deref(), Some("fk-plain"));
        assert_eq!(
            key("FACTORY_API_KEY='fk-single'\r\n").as_deref(),
            Some("fk-single")
        );
        assert_eq!(key("NOPE=1"), None);
        assert_eq!(key("FACTORY_API_KEY="), None);
        assert_eq!(key("FACTORY_API_KEY_OLD=x"), None);
        let mut bytes = b"BINARY=\xff\xfe\n".to_vec();
        bytes.extend_from_slice(b"FACTORY_API_KEY=fk-after");
        assert_eq!(
            key_from_env_file(&bytes)
                .map(|key| key.expose_secret().to_owned())
                .as_deref(),
            Some("fk-after"),
            "another line's bytes are never decoded"
        );
    }

    #[test]
    fn pools_give_standard_windows_then_core_and_resets_follow_the_vendor() {
        let now = Timestamp::from_millisecond(1_794_338_773_000).unwrap();
        let body = json!({"limits": {
            "standard": {
                "fiveHour": {"usedPercent": 20, "secondsRemaining": 3600},
                "weekly": {"usedPercent": 55, "windowEnd": 1_794_800_000},
                "monthly": {"usedPercent": 70, "windowEnd": "2026-11-01T00:00:00Z"}
            },
            "core": {"weekly": {"usedPercent": 5, "windowEnd": 1_794_800_000_000_u64},
                     "fiveHour": {"usedPercent": "12"}}
        }});
        let got: Vec<_> = windows(&body, now)
            .into_iter()
            .map(|window| {
                (
                    window.minutes,
                    window.name,
                    window.used_percent,
                    window.resets_at,
                )
            })
            .collect();
        let core = Some("Core".to_owned());
        assert_eq!(
            got,
            [
                (
                    Some(300),
                    None,
                    20.0,
                    Timestamp::from_millisecond(1_794_342_373_000).ok()
                ),
                (
                    Some(10_080),
                    None,
                    55.0,
                    Timestamp::from_second(1_794_800_000).ok()
                ),
                (Some(43_200), None, 0.0, None),
                (Some(300), core.clone(), 12.0, None),
                (
                    Some(10_080),
                    core,
                    5.0,
                    Timestamp::from_second(1_794_800_000).ok()
                ),
            ]
        );
        assert!(windows(&json!({"limits": []}), now).is_empty());
    }
}
