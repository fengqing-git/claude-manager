//! One reading of an agent's usage from one source: its windows as the agent's vendor counts
//! them (`docs/delegation.md`〈本機 agent 的額度〉). Every reader produces a [`Snapshot`]; the
//! book keeps its windows per agent, each under its [`Window::kind`]. Readers' input is
//! untrusted: names are bounded and shares clamped here.

use std::path::Path;

use cm_proto::{TeamQuotaSource, TeamQuotaWindow};
use jiff::Timestamp;
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Most windows one snapshot keeps; vendors name a handful.
pub(crate) const MAX_WINDOWS: usize = 12;
const MAX_NAME_CHARS: usize = 24;
/// A window up to this long waits for its reset like the 5-hour one; a longer one hands over.
const WAITED_MINUTES: u32 = 24 * 60;

/// One usage window.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Window {
    /// Its length; `None` for a pool with no stated length (credits).
    pub(crate) minutes: Option<u32>,
    /// What it covers when not everything: a model or family (`Pro`, `Flash`, `Opus`).
    pub(crate) name: Option<String>,
    /// Share used, 0–100 as the vendor says it (fractions kept; clamped when kept).
    pub(crate) used_percent: f64,
    pub(crate) resets_at: Option<Timestamp>,
    /// The vendor said the limit is reached, whatever the share.
    pub(crate) is_limited: bool,
}

impl Window {
    /// A window of `minutes` named `name`, `used_percent` used; reached at 100 %.
    pub(crate) fn new(
        minutes: Option<u32>,
        name: Option<&str>,
        used_percent: f64,
        resets_at: Option<Timestamp>,
    ) -> Self {
        let used_percent = if used_percent.is_finite() {
            used_percent
        } else {
            0.0
        };
        Self {
            minutes: minutes.filter(|minutes| *minutes > 0),
            name: name.map(clean_name).filter(|name| !name.is_empty()),
            used_percent,
            resets_at,
            is_limited: used_percent >= 100.0,
        }
    }

    /// The share used as kept: rounded, 0–100.
    pub(crate) fn percent(&self) -> u8 {
        percent(self.used_percent)
    }

    /// The key the book keeps it under, stable across readings: its length and its name, in
    /// `[a-z0-9_]` (`five_hour`, `seven_day`, `day_pro`, `month`, `credits`, `m90`).
    pub(crate) fn kind(&self) -> String {
        let base = match self.minutes {
            Some(290..=310) => "five_hour".to_owned(),
            Some(10_000..=10_160) => "seven_day".to_owned(),
            Some(1440) => "day".to_owned(),
            Some(43_200) => "month".to_owned(),
            Some(minutes) => format!("m{minutes}"),
            None => "credits".to_owned(),
        };
        match &self.name {
            Some(name) => format!("{base}_{}", slug(name)),
            None => base,
        }
    }

    /// How the scheduler treats it: up to a day it waits, longer it hands work over.
    pub(crate) fn class(&self) -> TeamQuotaWindow {
        match self.minutes {
            Some(minutes) if minutes <= WAITED_MINUTES => TeamQuotaWindow::FiveHour,
            _ => TeamQuotaWindow::Weekly,
        }
    }
}

/// Everything one source said at one moment.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Snapshot {
    pub(crate) source: TeamQuotaSource,
    /// When the vendor computed it: a record's time, a response's `Date`, else its arrival.
    pub(crate) observed_at: Timestamp,
    /// In the order to show them: unnamed by length, then named ones in the vendor's order.
    pub(crate) windows: Vec<Window>,
}

impl Snapshot {
    pub(crate) fn new(
        source: TeamQuotaSource,
        observed_at: Timestamp,
        mut windows: Vec<Window>,
    ) -> Self {
        windows.truncate(MAX_WINDOWS);
        Self {
            source,
            observed_at,
            windows,
        }
    }
}

/// Why a read gave no reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// Nothing to read with: no credential, records, or program. Asked again at the usual
    /// pace.
    Missing,
    /// The credential's own expiry passed: the agent renews it itself.
    Expired,
    /// The vendor refused the credential (401, 403): nothing is asked until it changes.
    Denied,
    /// Anything else: asked again after a longer wait.
    Failed,
}

/// Tells credentials apart without keeping them: the first 8 bytes of a SHA-256.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Fingerprint([u8; 8]);

impl Fingerprint {
    pub(crate) fn of(bytes: &[u8]) -> Self {
        let digest = Sha256::digest(bytes);
        let mut first = [0; 8];
        first.copy_from_slice(&digest[..8]);
        Self(first)
    }

    /// A file's path, size and modification time, which change when it is written again;
    /// `None` when it is not there. Blocking.
    pub(crate) fn of_file(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        let modified = metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |since| since.as_nanos());
        let mut text = path.as_os_str().as_encoded_bytes().to_vec();
        text.extend_from_slice(&metadata.len().to_le_bytes());
        text.extend_from_slice(&modified.to_le_bytes());
        Some(Self::of(&text))
    }
}

/// A share as kept: rounded half up, 0–100.
pub(crate) fn percent(value: f64) -> u8 {
    if value.is_nan() {
        return 0;
    }
    // Clamped to 0–100 first, so the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = value.clamp(0.0, 100.0).round() as u8;
    rounded
}

/// A time as vendors write it: ISO 8601 text, or epoch seconds (milliseconds above 1e11), as
/// a number or digits.
/// Whether Codex's `credits` let the account go on past its windows: credits left, or no cap
/// at all.
pub(crate) fn runs_on_credits(credits: Option<&Value>) -> bool {
    credits.is_some_and(|credits| {
        ["hasCredits", "has_credits", "unlimited"]
            .iter()
            .any(|key| credits.get(key) == Some(&Value::Bool(true)))
    })
}

pub(crate) fn time_of(value: &Value) -> Option<Timestamp> {
    match value {
        Value::Number(number) => epoch(number.as_f64()?),
        Value::String(text) => {
            let text = text.trim();
            if text.is_empty() || text.len() > 64 {
                return None;
            }
            if text.bytes().all(|byte| byte.is_ascii_digit()) {
                return epoch(text.parse::<f64>().ok()?);
            }
            text.parse::<Timestamp>().ok().or_else(|| {
                // Without an offset, UTC.
                text.parse::<jiff::civil::DateTime>()
                    .ok()?
                    .to_zoned(jiff::tz::TimeZone::UTC)
                    .ok()
                    .map(|zoned| zoned.timestamp())
            })
        }
        _ => None,
    }
}

/// A number as vendors write it: a JSON number, or one in text.
pub(crate) fn number_of(value: &Value) -> Option<f64> {
    let number = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) if text.len() <= 64 => text.trim().parse::<f64>().ok()?,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

fn epoch(value: f64) -> Option<Timestamp> {
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    let milliseconds = if value > 1e11 { value } else { value * 1000.0 };
    // Bounded above by jiff's own range check.
    #[allow(clippy::cast_possible_truncation)]
    Timestamp::from_millisecond(milliseconds as i64).ok()
}

fn clean_name(name: &str) -> String {
    name.chars()
        .filter(|character| !character.is_control())
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// `Flash Lite` → `flash_lite`; a name with no ASCII letters or digits by its hash.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('_') {
            slug.push('_');
        }
    }
    let slug = slug.trim_end_matches('_');
    if slug.is_empty() {
        let digest = Sha256::digest(name.as_bytes());
        return digest[..4]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
    }
    slug.chars().take(MAX_NAME_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn kinds_say_length_and_name_and_classes_wait_up_to_a_day() {
        let window = |minutes, name| Window::new(minutes, name, 10.0, None);
        assert_eq!(window(Some(299), None).kind(), "five_hour");
        assert_eq!(window(Some(10_080), None).kind(), "seven_day");
        assert_eq!(
            window(Some(1440), Some("Flash Lite")).kind(),
            "day_flash_lite"
        );
        assert_eq!(window(Some(43_200), Some("Core")).kind(), "month_core");
        assert_eq!(window(None, None).kind(), "credits");
        assert_eq!(window(Some(90), None).kind(), "m90");
        assert_eq!(
            window(Some(0), None).minutes,
            None,
            "no length is no length"
        );
        assert_eq!(window(Some(1440), None).class(), TeamQuotaWindow::FiveHour);
        assert_eq!(window(Some(1441), None).class(), TeamQuotaWindow::Weekly);
        assert_eq!(window(None, None).class(), TeamQuotaWindow::Weekly);
        let odd = window(Some(1440), Some("模型\u{7}"));
        assert_eq!(odd.name.as_deref(), Some("模型"));
        assert!(
            odd.kind()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        );
    }

    #[test]
    fn shares_round_and_clamp_and_a_full_one_is_reached() {
        assert_eq!(Window::new(None, None, 103.0, None).percent(), 100);
        assert!(Window::new(None, None, 100.0, None).is_limited);
        assert!(!Window::new(None, None, 99.6, None).is_limited);
        assert_eq!(Window::new(None, None, 99.5, None).percent(), 100);
        assert_eq!(Window::new(None, None, f64::NAN, None).percent(), 0);
        assert_eq!(percent(-3.0), 0);
    }

    #[test]
    fn times_read_in_every_shape_vendors_write() {
        let second = Timestamp::from_second(1_794_897_479).unwrap();
        assert_eq!(time_of(&json!(1_794_897_479)), Some(second));
        assert_eq!(time_of(&json!(1_794_897_479_000_u64)), Some(second));
        assert_eq!(time_of(&json!("1794897479")), Some(second));
        assert_eq!(
            time_of(&json!("2026-11-11T06:59:59.589678+00:00")),
            "2026-11-11T06:59:59.589678Z".parse().ok()
        );
        assert_eq!(
            time_of(&json!("2026-11-21T02:28:26")),
            "2026-11-21T02:28:26Z".parse().ok()
        );
        assert_eq!(time_of(&json!("soon")), None);
        assert_eq!(time_of(&json!(null)), None);
        assert_eq!(time_of(&json!(-5)), None);
        assert_eq!(number_of(&json!("12.5")), Some(12.5));
        assert_eq!(number_of(&json!(true)), None);
    }

    #[test]
    fn fingerprints_tell_credentials_and_files_apart() {
        assert_eq!(Fingerprint::of(b"a"), Fingerprint::of(b"a"));
        assert_ne!(Fingerprint::of(b"a"), Fingerprint::of(b"b"));
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("creds.json");
        assert_eq!(Fingerprint::of_file(&path), None);
        std::fs::write(&path, b"{}").unwrap();
        let first = Fingerprint::of_file(&path).unwrap();
        std::fs::write(&path, b"{\"a\":1}").unwrap();
        assert_ne!(Fingerprint::of_file(&path), Some(first), "its size changed");
    }
}
