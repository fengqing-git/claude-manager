//! What `agy -p /usage --output-format json` prints (Agent Speed QUOTAS 9.4 *Report* and
//! *Summary → windows*): Antigravity's quota summary in snake case, inside a print-mode result.

use serde_json::{Map, Value};

use super::super::window::{Window, time_of};

const WEEK_MINUTES: u32 = 7 * 24 * 60;
const FIVE_HOUR_MINUTES: u32 = 5 * 60;

/// The windows of a successful report; `None` for anything else, a report without a window
/// included.
pub(in crate::team) fn parse_report(stdout: &[u8]) -> Option<Vec<Window>> {
    let Ok(Value::Object(report)) = serde_json::from_slice::<Value>(stdout) else {
        return None;
    };
    if report.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return None;
    }
    let command = report.get("command")?.as_object()?;
    if command.get("name").and_then(Value::as_str) != Some("usage") {
        return None;
    }
    let windows = summary(command.get("data")?.as_object()?);
    (!windows.is_empty()).then_some(windows)
}

fn summary(data: &Map<String, Value>) -> Vec<Window> {
    let root = data
        .get("response")
        .and_then(Value::as_object)
        .unwrap_or(data);
    let Some(groups) = root.get("groups").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut windows = Vec::new();
    for group in groups.iter().filter_map(Value::as_object) {
        let name = group_name(member(group, "displayName", "name").and_then(Value::as_str));
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for bucket in buckets.iter().filter_map(Value::as_object) {
            if bucket.get("disabled") == Some(&Value::Bool(true)) {
                continue;
            }
            let (Some(minutes), Some(remaining)) = (minutes(bucket), remaining(bucket)) else {
                continue;
            };
            let used = ((1.0 - remaining) * 100.0 * 1e6).round() / 1e6;
            let resets_at = member(bucket, "resetTime", "reset_time").and_then(time_of);
            windows.push(Window::new(Some(minutes), name.as_deref(), used, resets_at));
        }
    }
    windows
}

/// The camel-case member, else its snake-case twin; the camel one wins even when null.
fn member<'a>(item: &'a Map<String, Value>, camel: &str, snake: &str) -> Option<&'a Value> {
    item.get(camel).or_else(|| item.get(snake))
}

/// The group a bucket of `display` belongs to; for a model id, the group whose windows limit it.
pub(in crate::team) fn group_name(display: Option<&str>) -> Option<String> {
    let display = display?;
    let lower = display.to_lowercase();
    let name = if lower.contains("gemini") && lower.contains("argon") {
        "Gemini Argon"
    } else if lower.contains("gemini") {
        "Gemini"
    } else if ["claude", "gpt", "third"]
        .iter()
        .any(|word| lower.contains(word))
    {
        "Claude/GPT"
    } else {
        display
    };
    Some(name.to_owned())
}

/// A week or five hours, from the bucket's window, id and name; any other bucket is skipped.
fn minutes(bucket: &Map<String, Value>) -> Option<u32> {
    let text = [
        bucket.get("window"),
        member(bucket, "bucketId", "id"),
        member(bucket, "displayName", "name"),
    ]
    .into_iter()
    .map(|value| match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    })
    .collect::<Vec<_>>()
    .join(" ")
    .to_lowercase()
    .replace('_', "-");
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["weekly", "week", "7d"]) {
        Some(WEEK_MINUTES)
    } else if has(&["5h", "5-hour", "five-hour", "five hour", "session"]) {
        Some(FIVE_HOUR_MINUTES)
    } else {
        None
    }
}

/// The share left, in any of the shapes the summary writes it.
fn remaining(bucket: &Map<String, Value>) -> Option<f64> {
    let direct = match member(bucket, "remainingFraction", "remaining_fraction") {
        Some(Value::Object(one_of))
            if one_of.get("case").and_then(Value::as_str) == Some("remainingFraction") =>
        {
            one_of.get("value").and_then(number)
        }
        Some(value) => number(value),
        None => None,
    };
    direct.or_else(|| {
        bucket
            .get("remaining")?
            .as_object()?
            .get("remainingFraction")
            .and_then(number)
    })
}

/// A JSON number, never text or a boolean.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64().filter(|number| number.is_finite()),
        _ => None,
    }
}
