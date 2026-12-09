//! One rollout line as the quota reads it (Agent Speed QUOTAS 3): a `token_count` event whose
//! `rate_limits` carry the account's windows, unless it is history copied from another thread
//! (METRICS 3.5), which a rollout's first `session_meta` tells apart.

use jiff::{SignedDuration, Timestamp};
use serde_json::{Map, Value};

use super::super::window::Window;

/// A line older than its rollout by more than this was copied from another thread.
const COPIED_BEFORE: SignedDuration = SignedDuration::from_secs(2);
const MAX_TIMESTAMP_BYTES: usize = 64;

/// Which lines of a rollout are its own, from its first `session_meta`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Origin {
    /// The first `session_meta` was read, or looked for at the file's start: later ones are
    /// copies.
    pub(super) is_known: bool,
    created: Option<Timestamp>,
    /// A paginated sub-agent's first own ordinal; lines below it are its parent's.
    first_ordinal: Option<u64>,
}

impl Origin {
    /// What the file's first line says; a rollout whose first line is no `session_meta` has no
    /// copied lines to tell apart.
    pub(super) fn of_first_line(line: &[u8]) -> Self {
        let mut origin = Self::default();
        if contains(line, b"session_meta") {
            note_meta(line, &mut origin);
        }
        origin.is_known = true;
        origin
    }

    fn is_copied(&self, at: Timestamp, envelope: &Map<String, Value>) -> bool {
        if let Some(created) = self.created
            && created
                .checked_sub(COPIED_BEFORE)
                .is_ok_and(|own_start| at < own_start)
        {
            return true;
        }
        match (
            self.first_ordinal,
            envelope.get("ordinal").and_then(ordinal),
        ) {
            (Some(first), Some(own)) => own < first,
            _ => false,
        }
    }
}

/// When `line` was written and the account's windows it states, when it is a `token_count`
/// with at least one usable window and its rollout's own; notes the first `session_meta` in
/// `origin`.
pub(super) fn limits(line: &[u8], origin: &mut Origin) -> Option<(Timestamp, Vec<Window>)> {
    if !origin.is_known && contains(line, b"session_meta") && note_meta(line, origin) {
        return None;
    }
    // Most lines are prompts, outputs and tool calls; only these two words make one worth
    // parsing.
    if !contains(line, b"token_count") || !contains(line, b"rate_limits") {
        return None;
    }
    let Ok(Value::Object(envelope)) = serde_json::from_slice::<Value>(line) else {
        return None;
    };
    let payload = envelope.get("payload")?.as_object()?;
    if envelope.get("type")?.as_str()? != "event_msg"
        || payload.get("type")?.as_str()? != "token_count"
    {
        return None;
    }
    let rate_limits = payload.get("rate_limits")?.as_object()?;
    let at = timestamp(envelope.get("timestamp")?)?;
    if origin.is_known && origin.is_copied(at, &envelope) {
        return None;
    }
    let windows = windows(rate_limits, at);
    (!windows.is_empty()).then_some((at, windows))
}

/// The windows of one `rate_limits`: `primary` first, a kind seen twice keeping the first.
pub(super) fn windows(rate_limits: &Map<String, Value>, at: Timestamp) -> Vec<Window> {
    match rate_limits.get("limit_id") {
        None | Some(Value::Null) => {}
        Some(Value::String(id)) if id == "codex" => {}
        // Other buckets (`premium`) are not the account's limits.
        Some(_) => return Vec::new(),
    }
    let mut windows: Vec<Window> = Vec::new();
    for slot in ["primary", "secondary"] {
        let Some(window) = rate_limits
            .get(slot)
            .and_then(Value::as_object)
            .and_then(|slot| window(slot, at))
        else {
            continue;
        };
        if windows.iter().all(|kept| kept.kind() != window.kind()) {
            windows.push(window);
        }
    }
    // Credits left carry the account past every window.
    if super::super::window::runs_on_credits(rate_limits.get("credits")) {
        for window in &mut windows {
            window.is_limited = false;
        }
        return windows;
    }
    let is_reached = matches!(
        rate_limits.get("rate_limit_reached_type"),
        Some(Value::String(reached)) if !reached.is_empty()
    );
    if is_reached && !windows.iter().any(|window| window.is_limited) {
        // Codex says a limit is reached without naming which, and the shares lag behind it:
        // the fullest window is the one that ran out.
        let fullest = windows.iter_mut().reduce(|fullest, window| {
            if window.used_percent > fullest.used_percent {
                window
            } else {
                fullest
            }
        });
        if let Some(fullest) = fullest {
            fullest.is_limited = true;
        }
    }
    windows
}

fn window(slot: &Map<String, Value>, at: Timestamp) -> Option<Window> {
    let used = slot.get("used_percent").and_then(number)?;
    let minutes = truncated(slot.get("window_minutes").and_then(number)?);
    if minutes <= 0 {
        return None;
    }
    let resets_at = if let Some(resets_at) = slot.get("resets_at").and_then(number) {
        Timestamp::from_millisecond(truncated(resets_at).saturating_mul(1000)).ok()
    } else if let Some(after) = slot.get("resets_in_seconds").and_then(number) {
        let after = SignedDuration::from_millis(truncated(after * 1000.0));
        at.checked_add(after).ok()
    } else {
        None
    };
    let minutes = u32::try_from(minutes).unwrap_or(u32::MAX);
    Some(Window::new(Some(minutes), None, used, resets_at))
}

/// Notes `line` as the rollout's first `session_meta`; false when it is none.
fn note_meta(line: &[u8], origin: &mut Origin) -> bool {
    let Ok(Value::Object(envelope)) = serde_json::from_slice::<Value>(line) else {
        return false;
    };
    if envelope.get("type").and_then(Value::as_str) != Some("session_meta") {
        return false;
    }
    origin.is_known = true;
    origin.created = envelope.get("timestamp").and_then(timestamp);
    origin.first_ordinal = envelope
        .get("payload")
        .and_then(|payload| payload.get("subagent_history_start_ordinal"))
        .and_then(ordinal);
    true
}

fn timestamp(value: &Value) -> Option<Timestamp> {
    let text = value.as_str()?;
    if text.len() > MAX_TIMESTAMP_BYTES {
        return None;
    }
    text.parse().ok()
}

/// An integer literal from 0 to 2^63 − 1; anything else (a fraction, an exponent, text) is
/// no ordinal.
fn ordinal(value: &Value) -> Option<u64> {
    let Value::Number(number) = value else {
        return None;
    };
    number
        .as_u64()
        .filter(|ordinal| i64::try_from(*ordinal).is_ok())
}

/// A JSON number, never text: Codex writes numbers.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|number| number.is_finite()),
        _ => None,
    }
}

/// Toward zero, saturating, as Codex's own readers truncate.
fn truncated(value: f64) -> i64 {
    // Saturating by the language's float-to-int rule, NaN excluded by the callers.
    #[allow(clippy::cast_possible_truncation)]
    let truncated = value.trunc() as i64;
    truncated
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|candidate| candidate == needle)
}
