//! Why a helper's Claude Code or git failed, from what it said, in terms a person can act
//! on. What is not recognized keeps its first line.

use jiff::Timestamp;

use super::note::Note;
use super::stream;

const MAX_REASON_CHARS: usize = 200;
const MAX_RESET_CHARS: usize = 60;
/// What Claude Code says when its organization allows only older versions than this one.
const VERSION_REFUSED: &str = "newer than the maximum version";
const MAX_VERSION_CHARS: usize = 32;

/// The note for a run that ended with `said` (its error result or what it wrote to stderr),
/// or `None` when nothing in it is recognized.
pub(super) fn of_claude(helper: &str, said: &str) -> Option<Note> {
    let lowered = said.to_lowercase();
    let helper = helper.to_owned();
    if is_disk_full(&lowered) {
        return Some(Note::DiskFull { helper });
    }
    if is_conversation_missing(said) {
        return Some(Note::ConversationMissing { helper });
    }
    if lowered.contains(VERSION_REFUSED) {
        return Some(Note::ClaudeVersionNotAllowed {
            helper,
            max: newest_allowed(&lowered),
        });
    }
    if says_signed_out(&lowered) {
        return Some(Note::SignedOut { helper });
    }
    // A rate limit of the API itself (429, "Rate limit exceeded") passes within minutes and
    // is tried again (`recovery`); only the subscription's limits rest the worker.
    let is_limited = [
        "usage limit",
        "limit reached",
        "hit your limit",
        "you've hit your",
        "you\u{2019}ve hit your",
        "out of extra usage",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase));
    is_limited.then(|| Note::UsageLimit {
        helper,
        reset: reset_time(said),
        window: limit_window(&lowered),
    })
}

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

/// Like [`of_claude`] for a one-line "success" result, which may be a real report that only
/// mentions a limit or a sign-in ("Added rate limiting", "Fixed the /login page"): only
/// Claude Code's own wording counts.
pub(super) fn of_claude_line(helper: &str, said: &str) -> Option<Note> {
    let lowered = said.to_lowercase();
    let is_own_words = [
        "not logged in",
        "invalid api key",
        "please run /login",
        "oauth token has expired",
        "oauth session expired",
        "authentication_error",
        "you've hit your",
        "you\u{2019}ve hit your",
        "usage limit reached",
        "limit reached \u{2219}",
        "limit reached \u{b7}",
        "out of extra usage",
        VERSION_REFUSED,
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase));
    if is_own_words {
        of_claude(helper, said)
    } else {
        None
    }
}

/// Which window a limit message names: Claude Code says "5-hour limit", "weekly limit", or a
/// model's weekly limit ("Opus limit", "Sonnet limit", "Fable limit").
pub(crate) fn limit_window(lowered: &str) -> Option<cm_proto::TeamQuotaWindow> {
    if lowered.contains("5-hour")
        || lowered.contains("five-hour")
        || lowered.contains("session limit")
    {
        Some(cm_proto::TeamQuotaWindow::FiveHour)
    } else if [
        "weekly",
        "opus limit",
        "sonnet limit",
        "fable limit",
        "seven_day",
    ]
    .iter()
    .any(|word| lowered.contains(word))
    {
        Some(cm_proto::TeamQuotaWindow::Weekly)
    } else {
        None
    }
}

/// Claude Code could not find the conversation it was asked to resume.
pub(super) fn is_conversation_missing(said: &str) -> bool {
    let lowered = said.to_lowercase();
    lowered.contains("no conversation found")
        || (lowered.contains("signature") && lowered.contains("thinking"))
}

/// Like [`of_claude`] for an agent on this computer, which words sign-in and limit problems
/// its own way.
pub(super) fn of_agent(agent: &str, said: &str) -> Option<Note> {
    let lowered = said.to_lowercase();
    let agent = agent.to_owned();
    if is_disk_full(&lowered) {
        return Some(Note::AgentDiskFull { agent });
    }
    let is_signed_out = [
        "/login",
        "invalid api key",
        "not logged in",
        "authentication_error",
        "oauth token has expired",
        "please log in",
        "codex login",
        "401 unauthorized",
        "login required",
        "please set an auth method",
        "gemini_api_key",
        // Catalog CLIs (`agents::catalog`): Kimi Code, Crush, Goose, Copilot CLI, Cursor CLI.
        "no model configured",
        "no providers configured",
        "no provider configured",
        "missing_credential",
        "no api key",
        "no authentication information found",
        "[unauthenticated]",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase));
    if is_signed_out {
        return Some(Note::AgentSignedOut { agent });
    }
    let is_limited = [
        "usage limit",
        "rate limit",
        "rate_limit",
        "limit reached",
        "hit your limit",
        "quota exceeded",
        // Antigravity: "Individual quota reached. … Resets in 127h14m10s."
        "quota reached",
        "resource_exhausted",
        "429 too many requests",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase));
    is_limited.then(|| Note::AgentUsageLimit {
        agent,
        reset: reset_time(said),
    })
}

/// Words of a disk with no room left (lower case).
/// The first version named after "maximum version" (`2.1.300`, say), if any looks like one.
fn newest_allowed(lowered: &str) -> Option<String> {
    let (_, after) = lowered.split_once("maximum version")?;
    let start = after.find(|character: char| character.is_ascii_digit())?;
    let version: String = after[start..]
        .chars()
        .take_while(|character| character.is_ascii_digit() || *character == '.')
        .take(MAX_VERSION_CHARS)
        .collect();
    let version = version.trim_end_matches('.');
    let parts: Vec<&str> = version.split('.').collect();
    (parts.len() >= 2 && parts.iter().all(|part| !part.is_empty())).then(|| version.to_owned())
}

fn is_disk_full(lowered: &str) -> bool {
    [
        "no space left on device",
        "enospc",
        "disk quota exceeded",
        "not enough space on the disk",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase))
}

/// The note for git failing in a worktree the git guard took the link out of.
pub(super) fn of_git(problem: &str) -> Option<Note> {
    problem
        .to_lowercase()
        .contains("invalid gitfile format")
        .then_some(Note::GitGuardMoved)
}

/// The note for git failing to prepare the branch.
pub(super) fn of_branch(helper: &str, problem: String) -> Note {
    if let Some(note) = of_git(&problem) {
        return note;
    }
    let lowered = problem.to_lowercase();
    let helper = helper.to_owned();
    if [
        "read-only file system",
        "permission denied",
        "operation not permitted",
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase))
    {
        return Note::FolderReadOnly { helper };
    }
    if ["no such file or directory", "not a git repository"]
        .iter()
        .any(|phrase| lowered.contains(phrase))
    {
        return Note::FolderNotShared {
            helper,
            problem: None,
        };
    }
    Note::BranchFailed { problem }
}

/// The first line worth showing, short.
pub(super) fn reason(said: &str) -> Option<String> {
    said.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| stream::clean(line, MAX_REASON_CHARS))
}

/// How long a worker out of quota rests when its message does not say until when.
pub(super) const LIMIT_REST: jiff::SignedDuration = jiff::SignedDuration::from_mins(30);
/// The same for an agent on this computer: its task would otherwise start, and fail at once,
/// every half hour until the limit resets, which may be days away.
pub(super) const AGENT_LIMIT_REST: jiff::SignedDuration = jiff::SignedDuration::from_hours(2);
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
    limit_until_or(reset, now, zone, LIMIT_REST)
}

/// Like [`limit_until`] for an agent on this computer, which rests [`AGENT_LIMIT_REST`] when
/// its message does not say until when.
pub(super) fn agent_limit_until(
    reset: Option<&str>,
    now: Timestamp,
    zone: &jiff::tz::TimeZone,
) -> Timestamp {
    limit_until_or(reset, now, zone, AGENT_LIMIT_REST)
}

fn limit_until_or(
    reset: Option<&str>,
    now: Timestamp,
    zone: &jiff::tz::TimeZone,
    rest: jiff::SignedDuration,
) -> Timestamp {
    let fallback = now + rest;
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
    fn recognizes_a_helper_that_is_signed_out() {
        for said in [
            "Invalid API key · Please run /login",
            "Error: authentication_error: OAuth token has expired",
            "Not logged in",
            "Failed to authenticate: OAuth session expired and could not be refreshed",
        ] {
            assert!(says_signed_out(said), "{said}");
            assert_eq!(
                of_claude_line("Lucky", said),
                Some(Note::SignedOut {
                    helper: "Lucky".into()
                }),
                "{said}"
            );
            assert_eq!(
                of_claude("Lucky", said),
                Some(Note::SignedOut {
                    helper: "Lucky".into()
                }),
                "{said}"
            );
        }
    }

    #[test]
    fn an_organization_that_allows_only_older_claude_codes_says_which_to_install() {
        assert_eq!(
            of_claude(
                "Lucky",
                "Error: Claude Code 2.1.332 is newer than the maximum version (2.1.300) \
                 allowed by your organization."
            ),
            Some(Note::ClaudeVersionNotAllowed {
                helper: "Lucky".into(),
                max: Some("2.1.300".into()),
            })
        );
        assert_eq!(
            of_claude_line(
                "Lucky",
                "Claude Code 2.1.332 is newer than the maximum version: 2.1.30."
            ),
            Some(Note::ClaudeVersionNotAllowed {
                helper: "Lucky".into(),
                max: Some("2.1.30".into()),
            })
        );
        assert_eq!(
            of_claude(
                "Lucky",
                "Claude Code 2.1.332 is newer than the maximum version"
            ),
            Some(Note::ClaudeVersionNotAllowed {
                helper: "Lucky".into(),
                max: None,
            })
        );
        let note = of_claude("Lucky", "is newer than the maximum version 2.1.300").unwrap();
        assert!(
            note.text(cm_model::Language::En)
                .contains("In Lucky's terminal, run `claude install 2.1.300`"),
            "{}",
            note.text(cm_model::Language::En)
        );
        assert_eq!(note.kind(), cm_proto::TeamNoteKind::ClaudeDidNotStart);
    }

    #[test]
    fn a_full_disk_is_said_as_such() {
        assert_eq!(
            of_claude("Lucky", "Error: ENOSPC: no space left on device, write"),
            Some(Note::DiskFull {
                helper: "Lucky".into()
            })
        );
        assert_eq!(
            of_agent("Codex", "fatal: No space left on device"),
            Some(Note::AgentDiskFull {
                agent: "Codex".into()
            })
        );
    }

    #[test]
    fn recognizes_usage_limits_and_when_they_reset() {
        assert_eq!(
            of_claude("Lucky", "5-hour limit reached ∙ resets 7pm (Asia/Taipei)"),
            Some(Note::UsageLimit {
                helper: "Lucky".into(),
                reset: Some("7pm (Asia/Taipei)".into()),
                window: Some(cm_proto::TeamQuotaWindow::FiveHour),
            })
        );
        assert_eq!(
            of_claude("Lucky", "Claude AI usage limit reached|1700000000"),
            Some(Note::UsageLimit {
                helper: "Lucky".into(),
                reset: Some("2023-11-14 22:13:20 UTC".into()),
                window: None,
            })
        );
        assert_eq!(of_claude("Lucky", "TypeError: x is undefined"), None);
    }

    #[test]
    fn recognizes_the_current_limit_wording_and_its_window() {
        // Claude Code 2.1.330: "You've hit your <window> · resets <time>".
        assert_eq!(
            of_claude(
                "Ultra",
                "You've hit your 5-hour limit · resets 7pm (Asia/Taipei)"
            ),
            Some(Note::UsageLimit {
                helper: "Ultra".into(),
                reset: Some("7pm (Asia/Taipei)".into()),
                window: Some(cm_proto::TeamQuotaWindow::FiveHour),
            })
        );
        for said in [
            "You've hit your weekly limit · resets Nov 24, 9am (Asia/Taipei)",
            "You\u{2019}ve hit your Opus limit · resets Mon 9am · progress saved",
            "You've hit your Sonnet limit · resets in 3 days",
        ] {
            let note = of_claude("Ultra", said);
            assert!(
                matches!(
                    note,
                    Some(Note::UsageLimit {
                        window: Some(cm_proto::TeamQuotaWindow::Weekly),
                        ..
                    })
                ),
                "{said}: {note:?}"
            );
        }
    }

    #[test]
    fn an_api_rate_limit_is_not_the_subscription_running_out() {
        assert_eq!(of_claude("Lucky", "API Error: Rate limit exceeded"), None);
        assert!(super::super::recovery::is_transient(
            "API Error: 429 {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\"}}"
        ));
    }

    #[test]
    fn a_one_line_report_that_mentions_limits_is_a_report() {
        for report in [
            "Added rate limiting to the login endpoint.",
            "Fixed the usage limit banner and the /login page.",
        ] {
            assert_eq!(of_claude_line("Lucky", report), None, "{report}");
        }
        assert!(matches!(
            of_claude_line("Lucky", "You've hit your weekly limit · resets Mon 9am"),
            Some(Note::UsageLimit { .. })
        ));
        assert_eq!(
            of_claude_line("Lucky", "Not logged in · Please run /login"),
            Some(Note::SignedOut {
                helper: "Lucky".into()
            })
        );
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
        let antigravity = "Individual quota reached. Please upgrade your subscription to \
                           increase your limits. Resets in 127h14m10s.";
        let Some(Note::AgentUsageLimit { reset, .. }) = of_agent("Antigravity", antigravity) else {
            panic!("a quota reached is a usage limit");
        };
        assert_eq!(reset.as_deref(), Some("in 127h14m10s"));
        let at = |reset: &str| agent_limit_until(Some(reset), now, &zone).to_string();
        assert_eq!(at("in 127h14m10s"), "2026-11-29T09:14:10Z");
        assert_eq!(at("in 1d 2h"), "2026-11-25T04:00:00Z");
    }

    #[test]
    fn reads_the_reset_codex_gives_and_rests_an_agent_longer_without_one() {
        let zone = jiff::tz::TimeZone::get("Asia/Taipei").unwrap();
        let now: Timestamp = "2026-11-24T02:00:00Z".parse().unwrap();
        let at = |reset: &str| agent_limit_until(Some(reset), now, &zone).to_string();
        // Codex says the time on this computer's clock, with the day when it is not today.
        let codex = "You've hit your usage limit. Upgrade to Pro, visit the usage page to \
                     purchase more credits or try again at Nov 28th, 2026 3:05 PM.";
        let Some(Note::AgentUsageLimit { reset, .. }) = of_agent("Codex", codex) else {
            panic!("a usage limit");
        };
        assert_eq!(reset.as_deref(), Some("at Nov 28th, 2026 3:05 PM"));
        assert_eq!(at("at Nov 28th, 2026 3:05 PM"), "2026-11-28T07:05:00Z");
        assert_eq!(at("at Dec 1st, 2026 9:00 AM"), "2026-12-01T01:00:00Z");
        assert_eq!(at("at 3:05 PM"), "2026-11-24T07:05:00Z");
        // Without a reset it can read, an agent rests two hours rather than half an hour.
        assert_eq!(at("later"), "2026-11-24T04:00:00Z");
        assert_eq!(
            agent_limit_until(None, now, &zone).to_string(),
            "2026-11-24T04:00:00Z"
        );
        assert_eq!(
            at("at Nov 2nd, 2026 3:05 PM"),
            "2026-11-24T04:00:00Z",
            "past"
        );
    }

    #[test]
    fn recognizes_agents_that_are_signed_out_or_limited() {
        assert_eq!(
            of_agent("Codex", "Error: 401 Unauthorized: run `codex login`"),
            Some(Note::AgentSignedOut {
                agent: "Codex".into()
            })
        );
        assert_eq!(
            of_agent(
                "Codex",
                "You've hit your usage limit. Upgrade to Pro or try again in 2 days 3 hours."
            ),
            Some(Note::AgentUsageLimit {
                agent: "Codex".into(),
                reset: Some("in 2 days 3 hours".into()),
            })
        );
        assert_eq!(
            of_agent("Gemini", "Please set an Auth method in your settings"),
            Some(Note::AgentSignedOut {
                agent: "Gemini".into()
            })
        );
        assert_eq!(
            of_agent("Codex", "error: the test failed at line 429"),
            None
        );
        assert_eq!(
            of_agent(
                "Crush",
                "Error: no providers configured - please run 'crush' to set up a provider"
            ),
            Some(Note::AgentSignedOut {
                agent: "Crush".into()
            })
        );
    }

    #[test]
    fn git_failures_point_at_the_folder_when_they_can() {
        assert_eq!(
            of_branch(
                "Lucky",
                "fatal: could not create work tree dir: Read-only file system".into()
            ),
            Note::FolderReadOnly {
                helper: "Lucky".into()
            }
        );
        assert_eq!(
            of_branch(
                "Lucky",
                "fatal: not a git repository (or any parent)".into()
            ),
            Note::FolderNotShared {
                helper: "Lucky".into(),
                problem: None,
            }
        );
        assert_eq!(
            of_branch("Lucky", "git worktree add failed with exit code 3".into()),
            Note::BranchFailed {
                problem: "git worktree add failed with exit code 3".into()
            }
        );
    }

    #[test]
    fn a_worktree_link_the_git_guard_moved_says_so() {
        let problem =
            "git diff failed: fatal: invalid gitfile format: /r/.claude/worktrees/cm-x/.git";
        assert_eq!(of_git(problem), Some(Note::GitGuardMoved));
        assert_eq!(of_branch("Lucky", problem.into()), Note::GitGuardMoved);
        assert_eq!(of_git("fatal: not a git repository"), None);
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
