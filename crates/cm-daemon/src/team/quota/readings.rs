//! Usage readings out of what Claude Code prints: the `rate_limit_event` lines of
//! `--output-format stream-json` (one window at a time, whenever its reading changes), and
//! the report `/usage` hands back in `-p` mode (every window at once). Both are untrusted:
//! fields are bounded and anything unexpected is skipped.

use jiff::Timestamp;
use serde_json::Value;

use super::book::{Reading, unnamed_kind};

/// Most rows of one `/usage` report read.
const MAX_ROWS: usize = 16;
const MAX_KIND_CHARS: usize = 48;

/// The window one `rate_limit_event` line reports, when it is one.
pub(in crate::team) fn from_event(line: &Value, now: Timestamp) -> Option<(String, Reading)> {
    if line.get("type")?.as_str()? != "rate_limit_event" {
        return None;
    }
    let info = line.get("rate_limit_info")?;
    let status = info.get("status")?.as_str()?;
    let is_limited = match status {
        "rejected" => true,
        "allowed" | "allowed_warning" => false,
        _ => return None,
    };
    let resets_at = info
        .get("resetsAt")
        .and_then(Value::as_i64)
        .and_then(|seconds| Timestamp::from_second(seconds).ok());
    let used_percent = info.get("utilization").and_then(Value::as_f64).map(percent);
    let kind = match info.get("rateLimitType").and_then(Value::as_str) {
        Some(kind) => kind_name(kind)?,
        None if is_limited => unnamed_kind(resets_at?, now).to_owned(),
        None => return None,
    };
    Some((
        kind,
        Reading {
            used_percent: if is_limited { Some(100) } else { used_percent },
            resets_at,
            is_limited,
            observed_at: now,
        },
    ))
}

/// One window a `/usage` report names, with the name it gives a window of one model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Reported {
    pub(in crate::team) kind: String,
    pub(in crate::team) reading: Reading,
    pub(in crate::team) name: Option<String>,
}

/// Every window a `/usage` report in one stream-json line names: `usage_report` on the
/// message that carries the report's text. A `weekly_scoped` row is kept under the kind
/// Claude Code's own events give the same window (`Sonnet only` → `seven_day_sonnet`).
pub(in crate::team) fn from_usage_report(line: &Value, now: Timestamp) -> Vec<Reported> {
    let report = line.get("usage_report").or_else(|| {
        line.get("message")
            .and_then(|message| message.get("usage_report"))
    });
    let Some(rows) = report
        .and_then(|report| report.get("rate_limits"))
        .and_then(|limits| limits.get("limits"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    rows.iter()
        .take(MAX_ROWS)
        .filter_map(|row| {
            let (kind, name) = match row.get("kind")?.as_str()? {
                "session" => ("five_hour".to_owned(), None),
                "weekly_all" => ("seven_day".to_owned(), None),
                "weekly_scoped" => {
                    let name = row
                        .get("scope")
                        .and_then(|scope| scope.get("model"))
                        .and_then(|model| model.get("display_name"))
                        .and_then(Value::as_str)
                        .and_then(super::scoped::clean_name);
                    let kind = super::scoped::kind_of_scope(name.as_deref().unwrap_or(""));
                    (kind, name)
                }
                _ => return None,
            };
            let used = percent_of_hundred(row.get("percent")?.as_f64()?);
            let resets_at = row
                .get("resets_at")
                .and_then(Value::as_str)
                .and_then(|text| text.parse::<Timestamp>().ok());
            Some(Reported {
                kind,
                reading: Reading {
                    used_percent: Some(used),
                    resets_at,
                    is_limited: used >= 100,
                    observed_at: now,
                },
                name,
            })
        })
        .collect()
}

/// Claude Code's own window names, bounded to what may be kept.
fn kind_name(kind: &str) -> Option<String> {
    let is_plain = !kind.is_empty()
        && kind.len() <= MAX_KIND_CHARS
        && kind.chars().all(|character| {
            character.is_ascii_lowercase() || character == '_' || character.is_ascii_digit()
        });
    is_plain.then(|| kind.to_owned())
}

/// `utilization` is a share, 0 to 1; a value past 1 is read as a percentage already.
fn percent(utilization: f64) -> u8 {
    if utilization <= 1.0 {
        percent_of_hundred(utilization * 100.0)
    } else {
        percent_of_hundred(utilization)
    }
}

fn percent_of_hundred(value: f64) -> u8 {
    if value.is_nan() {
        return 0;
    }
    // Clamped to 0–100 first, so the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let rounded = value.clamp(0.0, 100.0).round() as u8;
    rounded
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn now() -> Timestamp {
        Timestamp::from_second(1_800_000_000).unwrap()
    }

    #[test]
    fn reads_the_window_a_rate_limit_event_names() {
        let line = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "status": "allowed_warning",
                "resetsAt": 1_800_003_600,
                "rateLimitType": "five_hour",
                "utilization": 0.914,
                "isUsingOverage": false,
            },
            "uuid": "u",
            "session_id": "s",
        });
        let (kind, reading) = from_event(&line, now()).unwrap();
        assert_eq!(kind, "five_hour");
        assert_eq!(reading.used_percent, Some(91));
        assert_eq!(
            reading.resets_at,
            Timestamp::from_second(1_800_003_600).ok()
        );
        assert!(!reading.is_limited);
    }

    #[test]
    fn a_rejected_event_is_a_reached_limit() {
        let line = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {"status": "rejected", "resetsAt": 1_800_400_000, "rateLimitType": "seven_day_opus"},
        });
        let (kind, reading) = from_event(&line, now()).unwrap();
        assert_eq!(kind, "seven_day_opus");
        assert!(reading.is_limited);
        assert_eq!(reading.used_percent, Some(100));
    }

    #[test]
    fn a_rejection_without_its_window_counts_by_its_reset() {
        let line = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {"status": "rejected", "resetsAt": 1_800_000_000 + 3 * 24 * 3600},
        });
        assert_eq!(from_event(&line, now()).unwrap().0, "seven_day");
        let unnamed = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed"}});
        assert_eq!(from_event(&unnamed, now()), None);
    }

    #[test]
    fn skips_other_lines_and_odd_values() {
        assert_eq!(from_event(&json!({"type": "result"}), now()), None);
        let odd = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {"status": "allowed", "rateLimitType": "Five Hour; DROP", "utilization": 0.5},
        });
        assert_eq!(from_event(&odd, now()), None);
        let unknown = json!({"type": "rate_limit_event", "rate_limit_info": {"status": "maybe"}});
        assert_eq!(from_event(&unknown, now()), None);
        let past = json!({
            "type": "rate_limit_event",
            "rate_limit_info": {"status": "allowed", "rateLimitType": "seven_day", "utilization": 7.5},
        });
        assert_eq!(from_event(&past, now()).unwrap().1.used_percent, Some(8));
    }

    #[test]
    fn reads_every_window_of_a_usage_report() {
        let line = json!({
            "type": "assistant",
            "message": {"content": [{"type": "text", "text": "Current session ..."}]},
            "usage_report": {
                "session": {"total_cost_usd": 0.0},
                "rate_limits": {"limits": [
                    {"kind": "session", "group": "session", "percent": 37.4, "resets_at": "2027-01-15T10:00:00Z", "severity": "normal", "is_active": true},
                    {"kind": "weekly_all", "group": "weekly", "percent": 100, "resets_at": "2027-01-19T08:00:00Z", "severity": "critical", "is_active": false},
                    {"kind": "weekly_scoped", "group": "weekly", "percent": 12, "resets_at": null, "scope": {"model": {"display_name": "Sonnet only"}}, "severity": "normal", "is_active": false},
                    {"kind": "spend", "group": "extra", "percent": 5, "resets_at": null, "severity": "normal", "is_active": false},
                ]},
            },
        });
        let rows = from_usage_report(&line, now());
        let kinds: Vec<&str> = rows.iter().map(|row| row.kind.as_str()).collect();
        assert_eq!(
            kinds,
            ["five_hour", "seven_day", "seven_day_sonnet"],
            "the kind Claude Code's own events give Sonnet's weekly window"
        );
        assert_eq!(rows[0].reading.used_percent, Some(37));
        assert!(rows[1].reading.is_limited);
        assert_eq!(rows[2].reading.resets_at, None);
        assert_eq!(rows[2].name.as_deref(), Some("Sonnet only"));
        assert_eq!(rows[0].name, None);
    }

    #[test]
    fn a_line_without_a_report_reads_nothing() {
        assert!(from_usage_report(&json!({"type": "assistant", "message": {}}), now()).is_empty());
        let nested = json!({"message": {"usage_report": {"rate_limits": {"limits": [
            {"kind": "session", "percent": 5.0, "resets_at": "2027-01-15T10:00:00Z"},
        ]}}}});
        assert_eq!(from_usage_report(&nested, now()).len(), 1);
    }
}
