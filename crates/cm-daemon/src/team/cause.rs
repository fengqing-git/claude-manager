//! What a program's own words say went wrong: a sign-in that ended, a usage limit and until
//! when, a conversation that is gone.

use cm_chat::codex::without_address;
use jiff::Timestamp;

use super::stream;

const MAX_REASON_CHARS: usize = 200;
const MAX_RESET_CHARS: usize = 60;

/// Whether Claude Code's error says it is not signed in, or that its sign-in ended and could
/// not be renewed ("OAuth session expired and could not be refreshed").
pub(crate) fn says_signed_out(said: &str) -> bool {
    let lowered = said.to_lowercase();
    [
        "/login",
        "invalid api key",
        "not logged in",
        "authentication_error",
        "oauth token has expired",
        "oauth session expired",
        "please log in",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase))
}

/// Which window a limit message names: Claude Code says "5-hour limit", "weekly limit", or a
/// model's weekly limit ("Opus limit", "Sonnet limit", "Fable 5.2 limit").
pub(crate) fn limit_window(lowered: &str) -> Option<cm_proto::TeamQuotaWindow> {
    if lowered.contains("5-hour")
        || lowered.contains("five-hour")
        || lowered.contains("session limit")
    {
        Some(cm_proto::TeamQuotaWindow::FiveHour)
    } else if lowered.contains("weekly") || lowered.contains("seven_day") || is_of_a_model(lowered)
    {
        Some(cm_proto::TeamQuotaWindow::Weekly)
    } else {
        None
    }
}

/// Whether a limit is named after a model, with its version ("opus 5.6 limit") or without.
fn is_of_a_model(lowered: &str) -> bool {
    lowered.match_indices(" limit").any(|(at, _)| {
        let named = &lowered[..at];
        let model = match named.rsplit_once(' ') {
            Some((model, version)) if is_version(version) => model,
            _ => named,
        };
        ["opus", "sonnet", "fable"]
            .iter()
            .any(|known| model.ends_with(known))
    })
}

/// `5` or `5.6`; a point at its end ends a sentence.
fn is_version(word: &str) -> bool {
    word.split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Claude Code could not find the conversation it was asked to resume.
pub(crate) fn is_conversation_missing(said: &str) -> bool {
    let lowered = said.to_lowercase();
    lowered.contains("no conversation found")
        || (lowered.contains("signature") && lowered.contains("thinking"))
}

/// The first line worth showing, short and without the address of a service.
pub(crate) fn reason(said: &str) -> Option<String> {
    said.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| stream::clean(&without_address(line), MAX_REASON_CHARS))
}

/// How long a worker out of quota rests when its message does not say until when.
const LIMIT_REST: jiff::SignedDuration = jiff::SignedDuration::from_mins(30);
/// The longest a usage limit keeps a worker out.
const LONGEST_LIMIT: jiff::SignedDuration = jiff::SignedDuration::from_hours(24 * 7);

/// When a worker out of quota may work again: the reset its message gave (`reset` as
/// [`reset_time`] kept it), read against `now` in `zone` unless it names its own zone; else
/// half an hour from now. Never in the past, never more than a week away.
pub(crate) fn limit_until(
    reset: Option<&str>,
    now: Timestamp,
    zone: &jiff::tz::TimeZone,
) -> Timestamp {
    let fallback = now + LIMIT_REST;
    let Some(reset) = reset else {
        return fallback;
    };
    let lowered = reset.trim().to_lowercase();
    let parsed = relative(&lowered)
        .and_then(|after| now.checked_add(after).ok())
        .or_else(|| {
            lowered
                .strip_suffix(" utc")
                .and_then(|time| {
                    jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M:%S", time)
                        .or_else(|_| jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", time))
                        .ok()
                })
                .and_then(|time| time.to_zoned(jiff::tz::TimeZone::UTC).ok())
                .map(|zoned| zoned.timestamp())
        })
        .or_else(|| clock_time(&lowered, now, zone));
    match parsed {
        Some(until) if until > now => until.min(now + LONGEST_LIMIT),
        _ => fallback,
    }
}

/// `in 2 days 3 hours`, `in 3h 20m`, `in 45 minutes`, `in 127h14m10s`.
fn relative(text: &str) -> Option<jiff::SignedDuration> {
    let rest = text.strip_prefix("in ")?;
    let mut total = jiff::SignedDuration::ZERO;
    let mut number: Option<i64> = None;
    let mut is_any = false;
    let words = rest
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|word| !word.is_empty());
    'words: for word in words {
        if word == "and" && number.is_none() {
            continue;
        }
        // A word is one amount and unit or several run together (`14m10s`), or a number
        // whose unit is the next word.
        let mut part = word;
        while !part.is_empty() {
            let digits = part.bytes().take_while(u8::is_ascii_digit).count();
            let after = &part[digits..];
            let unit_end = after
                .bytes()
                .take_while(|byte| !byte.is_ascii_digit())
                .count();
            let unit = &after[..unit_end];
            let value = if digits == 0 {
                number.take()
            } else {
                part[..digits].parse().ok()
            };
            if digits > 0 && unit.is_empty() {
                number = value;
                break;
            }
            let Some(value) = value else {
                break 'words;
            };
            let seconds = match unit.trim_end_matches('.') {
                "d" | "day" | "days" => 86_400,
                "h" | "hr" | "hrs" | "hour" | "hours" => 3_600,
                "m" | "min" | "mins" | "minute" | "minutes" => 60,
                "s" | "sec" | "secs" | "second" | "seconds" => 1,
                _ => break 'words,
            };
            total =
                total.checked_add(jiff::SignedDuration::from_secs(value.checked_mul(seconds)?))?;
            is_any = true;
            part = &after[unit_end..];
        }
    }
    is_any.then_some(total)
}

/// `7pm (Asia/Taipei)`, `at 3:15 pm`, `15:15`, `nov 20, 5pm (asia/taipei)`: the next such time.
fn clock_time(text: &str, now: Timestamp, zone: &jiff::tz::TimeZone) -> Option<Timestamp> {
    let text = text.strip_prefix("at ").unwrap_or(text);
    let (text, named) = match text.split_once('(') {
        Some((time, rest)) => (time.trim(), rest.split(')').next()),
        None => (text.trim(), None),
    };
    let zone = match named {
        Some(name) => jiff::tz::TimeZone::get(name.trim()).ok().or_else(|| {
            // Its zone name in the case it is written, which the lower-casing lost.
            jiff::tz::db()
                .available()
                .find(|known| known.as_str().eq_ignore_ascii_case(name.trim()))
                .and_then(|known| jiff::tz::TimeZone::get(known.as_str()).ok())
        })?,
        None => zone.clone(),
    };
    let today = now.to_zoned(zone.clone()).date();
    let (date, is_year_given, time) = match text.rsplit_once(", ") {
        Some((day, time)) => {
            // Codex: `Nov 28th, 2026 3:05 PM`.
            let (year, time) = match time.split_once(' ') {
                Some((year, rest)) => match year.parse::<i16>() {
                    Ok(year) if year >= 2000 => (Some(year), rest),
                    _ => (None, time),
                },
                None => (None, time),
            };
            let date = month_day(day, year.unwrap_or_else(|| today.year()))?;
            (Some(date), year.is_some(), time)
        }
        None => (None, false, text),
    };
    let time = clock(time)?;
    let at = |date: jiff::civil::Date| date.to_datetime(time).to_zoned(zone.clone()).ok();
    let candidate = at(date.unwrap_or(today))?;
    if candidate.timestamp() > now {
        return Some(candidate.timestamp());
    }
    let next = match date {
        Some(_) if is_year_given => return None,
        Some(date) => date.checked_add(jiff::Span::new().years(1)).ok()?,
        None => today.tomorrow().ok()?,
    };
    at(next).map(|zoned| zoned.timestamp())
}

/// `7pm`, `7 pm`, `7:30pm`, `15:15`.
fn clock(text: &str) -> Option<jiff::civil::Time> {
    let compact: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '.')
        .collect();
    let (digits, meridiem) = if let Some(hours) = compact.strip_suffix("am") {
        (hours, Some(false))
    } else if let Some(hours) = compact.strip_suffix("pm") {
        (hours, Some(true))
    } else {
        (compact.as_str(), None)
    };
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (hour.parse::<i8>().ok()?, minute.parse::<i8>().ok()?),
        None => (digits.parse::<i8>().ok()?, 0),
    };
    let hour = match meridiem {
        Some(is_pm) => {
            if !(1..=12).contains(&hour) {
                return None;
            }
            (hour % 12) + if is_pm { 12 } else { 0 }
        }
        None => hour,
    };
    jiff::civil::Time::new(hour, minute, 0, 0).ok()
}

/// `nov 20` or `nov 28th` in `year`.
fn month_day(text: &str, year: i16) -> Option<jiff::civil::Date> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let (month, day) = text.trim().split_once(' ')?;
    let month = MONTHS.iter().position(|name| month.starts_with(name))?;
    let day = day.trim();
    let day = ["st", "nd", "rd", "th"]
        .iter()
        .find_map(|suffix| day.strip_suffix(suffix))
        .unwrap_or(day);
    let day: i8 = day.parse().ok()?;
    jiff::civil::Date::new(year, i8::try_from(month + 1).ok()?, day).ok()
}

/// When a limit resets, as the message says it: `resets 3pm (Asia/Taipei)`, or a Unix time
/// after `|` in the older form.
pub(crate) fn reset_time(said: &str) -> Option<String> {
    // Codex: `… or try again in 2 days 3 hours.`
    if let Some(at) = said.find("try again ").or_else(|| said.find("Try again ")) {
        let rest = &said[at + "try again ".len()..];
        let line = rest.lines().next().unwrap_or_default();
        let shown = stream::clean(line.trim_end_matches(['.', '·']), MAX_RESET_CHARS);
        return (!shown.is_empty()).then_some(shown);
    }
    if let Some(at) = said.find("resets").or_else(|| said.find("Resets")) {
        let rest = &said[at + "resets".len()..];
        let rest = rest.trim_start_matches([' ', ':']);
        let line = rest.lines().next().unwrap_or_default();
        let shown = stream::clean(line.trim_end_matches(['.', '·']), MAX_RESET_CHARS);
        return (!shown.is_empty()).then_some(shown);
    }
    let (_, after) = said.rsplit_once('|')?;
    let seconds: i64 = after.trim().parse().ok()?;
    Timestamp::from_second(seconds)
        .ok()
        .map(|time| time.strftime("%Y-%m-%d %H:%M:%S UTC").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_is_the_first_line_without_the_address_of_a_service() {
        let said = "\n  Error: no answer, url: http://127.0.0.1:8123/v1/responses\nand more";
        assert_eq!(reason(said).as_deref(), Some("Error: no answer"));
        assert_eq!(reason(" \n"), None);
    }

    #[test]
    fn recognizes_a_sign_in_that_ended() {
        for said in [
            "Invalid API key · Please run /login",
            "Error: authentication_error: OAuth token has expired",
            "Not logged in",
            "Failed to authenticate: OAuth session expired and could not be refreshed",
        ] {
            assert!(says_signed_out(said), "{said}");
        }
        assert!(!says_signed_out("TypeError: x is undefined"));
    }

    #[test]
    fn recognizes_the_window_a_limit_is_of_and_when_it_resets() {
        use cm_proto::TeamQuotaWindow::{FiveHour, Weekly};
        // Claude Code 2.1.330: "You've hit your <window> · resets <time>".
        for (said, window, reset) in [
            (
                "5-hour limit reached ∙ resets 7pm (Asia/Taipei)",
                Some(FiveHour),
                Some("7pm (Asia/Taipei)"),
            ),
            (
                "You've hit your weekly limit · resets Nov 24, 9am (Asia/Taipei)",
                Some(Weekly),
                Some("Nov 24, 9am (Asia/Taipei)"),
            ),
            (
                "You\u{2019}ve hit your Opus limit · resets Mon 9am · progress saved",
                Some(Weekly),
                Some("Mon 9am · progress saved"),
            ),
            (
                "You've hit your Opus 5.6 limit · resets Mon 9am",
                Some(Weekly),
                Some("Mon 9am"),
            ),
            (
                "Fable 5 limit reached ∙ resets Mon 9am",
                Some(Weekly),
                Some("Mon 9am"),
            ),
            (
                "Stopped on Opus. Limit reached on 5. Limit resets 7pm",
                None,
                Some("7pm"),
            ),
            (
                "Claude AI usage limit reached|1700000000",
                None,
                Some("2023-11-14 22:13:20 UTC"),
            ),
        ] {
            assert_eq!(limit_window(&said.to_lowercase()), window, "{said}");
            assert_eq!(reset_time(said).as_deref(), reset, "{said}");
        }
    }

    #[test]
    fn recognizes_a_conversation_that_cannot_be_resumed() {
        assert!(is_conversation_missing(
            "No conversation found with session ID: 2b3c4d5e-0000-4000-8000-000000000000"
        ));
        assert!(is_conversation_missing(
            "API Error: 400 messages.1.content.0: Invalid `signature` in `thinking` block"
        ));
        assert!(!is_conversation_missing("Error: something else"));
    }

    #[test]
    fn a_reset_becomes_the_time_the_worker_may_work_again() {
        let zone = jiff::tz::TimeZone::get("Asia/Taipei").unwrap();
        // 2026-11-18 10:00 in Taipei.
        let now: Timestamp = "2026-11-18T02:00:00Z".parse().unwrap();
        let at = |text: &str| limit_until(Some(text), now, &zone).to_string();
        assert_eq!(at("7pm (Asia/Taipei)"), "2026-11-18T11:00:00Z");
        assert_eq!(
            at("9am (Asia/Taipei)"),
            "2026-11-19T01:00:00Z",
            "tomorrow's"
        );
        assert_eq!(
            at("7pm (America/Los_Angeles)"),
            "2026-11-18T03:00:00Z",
            "its own today"
        );
        assert_eq!(
            at("at 3:15 PM"),
            "2026-11-18T07:15:00Z",
            "this computer's zone"
        );
        assert_eq!(at("15:15"), "2026-11-18T07:15:00Z");
        assert_eq!(at("Nov 20, 5pm (Asia/Taipei)"), "2026-11-20T09:00:00Z");
        assert_eq!(at("in 2 days 3 hours"), "2026-11-20T05:00:00Z");
        assert_eq!(at("in 3h 20m"), "2026-11-18T05:20:00Z");
        assert_eq!(at("in 45 minutes"), "2026-11-18T02:45:00Z");
        assert_eq!(at("2026-11-18 03:30 UTC"), "2026-11-18T03:30:00Z");
        assert_eq!(
            at("2026-11-18 03:30:20 UTC"),
            "2026-11-18T03:30:20Z",
            "to the second"
        );
        // Not readable, in the past, or absurdly far: half an hour, or a week at most.
        assert_eq!(at("soon"), "2026-11-18T02:30:00Z");
        assert_eq!(at("2023-11-14 22:13 UTC"), "2026-11-18T02:30:00Z");
        assert_eq!(at("in 90 days"), "2026-11-25T02:00:00Z");
        assert_eq!(
            limit_until(None, now, &zone).to_string(),
            "2026-11-18T02:30:00Z"
        );
    }

    #[test]
    fn reads_the_resets_agents_give_when_their_quota_runs_out() {
        let zone = jiff::tz::TimeZone::get("Asia/Taipei").unwrap();
        // 2026-11-24 10:00 in Taipei.
        let now: Timestamp = "2026-11-24T02:00:00Z".parse().unwrap();
        let at = |reset: &str| limit_until(Some(reset), now, &zone).to_string();
        let antigravity = "Individual quota reached. Please upgrade your subscription to \
                           increase your limits. Resets in 127h14m10s.";
        assert_eq!(reset_time(antigravity).as_deref(), Some("in 127h14m10s"));
        assert_eq!(at("in 127h14m10s"), "2026-11-29T09:14:10Z");
        assert_eq!(at("in 1d 2h"), "2026-11-25T04:00:00Z");
        // Codex says the time on this computer's clock, with the day when it is not today.
        let codex = "You've hit your usage limit. Upgrade to Pro, visit the usage page to \
                     purchase more credits or try again at Nov 28th, 2026 3:05 PM.";
        assert_eq!(
            reset_time(codex).as_deref(),
            Some("at Nov 28th, 2026 3:05 PM")
        );
        assert_eq!(at("at Nov 28th, 2026 3:05 PM"), "2026-11-28T07:05:00Z");
        assert_eq!(at("at Dec 1st, 2026 9:00 AM"), "2026-12-01T01:00:00Z");
        assert_eq!(at("at 3:05 PM"), "2026-11-24T07:05:00Z");
        assert_eq!(
            at("at Nov 2nd, 2026 3:05 PM"),
            "2026-11-24T02:30:00Z",
            "past"
        );
    }

    #[test]
    fn unknown_reasons_keep_their_first_line() {
        assert_eq!(
            reason("\n  Segmentation fault\nmore"),
            Some("Segmentation fault".into())
        );
        assert_eq!(reason("  \n"), None);
        assert!(reason(&"x".repeat(500)).unwrap().chars().count() <= MAX_REASON_CHARS);
    }
}
