//! Why a run ended, from what its program, its Claude Code or the provider said: one place that
//! reads their words. What is not recognized in a turn that failed is taken for something that
//! passes (the crew tries it again a few times, then stops it with these words); a program that
//! ended without a word of why just ended.

use cm_proto::CrewProblem;
use jiff::Timestamp;
use serde_json::Value;

use super::End;
use crate::team::stream;
use crate::team::{cause, recovery};

const MAX_DETAIL_CHARS: usize = 300;
/// A "success" this long or with more than one line is an answer, whatever it mentions.
const MAX_LINE_CHARS: usize = 300;
/// What Claude Code says when its organization allows only older versions than this one.
const VERSION_REFUSED: &str = "newer than the maximum version";

/// What words say, apart from where they were said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Says {
    VersionNotAllowed,
    SignedOut,
    Limit,
    Refused,
    /// The conversation to go on with cannot be resumed.
    ConversationGone,
    /// No room on the disk, which does not pass by itself.
    DiskFull,
    Passing,
}

const DISK_FULL: &[&str] = &[
    "no space left on device",
    "enospc",
    "disk quota exceeded",
    "not enough space on the disk",
];

const SIGNED_OUT: &[&str] = &[
    "/login",
    "invalid api key",
    "not logged in",
    "not signed in",
    "please log in",
    "please sign in",
    "sign in again",
    "login required",
    "authentication_error",
    "not authenticated",
    "oauth token has expired",
    "oauth session expired",
    "access token could not be refreshed",
    "refresh token was already used",
    "codex login",
    "401 unauthorized",
    "please set an auth method",
    "gemini_api_key",
    // Catalog CLIs (`team::agents::catalog`): Kimi Code, Crush, Goose, Copilot CLI, Cursor CLI.
    "no model configured",
    "no providers configured",
    "no provider configured",
    "missing_credential",
    "no api key",
    "no authentication information found",
    "[unauthenticated]",
];

/// The plan's limits; a rate limit of the service itself (429) passes within minutes.
const LIMIT: &[&str] = &[
    "usage limit",
    "usage_limit_reached",
    "limit reached",
    "hit your limit",
    "you've hit your",
    "you\u{2019}ve hit your",
    "out of extra usage",
    "credit balance is too low",
    "quota exceeded",
    // Antigravity: "Individual quota reached. … Resets in 127h14m10s."
    "quota reached",
    // Gemini CLI: "You have exhausted your capacity on this model. Your quota will reset after …"
    "exhausted your capacity",
    "exhausted your daily quota",
];

const REFUSED: &[&str] = &[
    "flagged for possible cybersecurity",
    "content was flagged",
    "was flagged as potentially",
    "violate our usage policy",
    "violates our usage polic",
    "violating our usage policy",
    "cyber_policy",
    "invalid_prompt",
    "content_filter",
    "content policy",
    "prohibited_content",
    "blocked by safety",
    "blocked due to safety",
    // The model itself: the same request is refused again.
    "model_not_found",
    "is not supported when using codex",
    "prompt is too long",
    "context_length_exceeded",
    "exceeds the context window",
    "ran out of room in the model's context window",
];

const CONVERSATION_GONE: &[&str] = &[
    "no conversation found",
    "no rollout found",
    "no saved session found",
    "conversation not found",
    "session not found",
    "invalid session identifier",
];

/// Besides [`recovery::is_transient`].
const PASSING: &[&str] = &[
    "not_found (code 404)",
    "404 not found",
    "status 404",
    "http 404",
    "rate limit",
    "rate_limit",
    "429",
    "resource_exhausted",
    "at capacity",
    "no capacity",
    "(code 5",
    "deadline_exceeded",
    "longer than a minute",
    "took longer than",
    "reconnecting",
    "network",
];

fn says(said: &str) -> Option<Says> {
    let lowered = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lowered.contains(word));
    if lowered.contains(VERSION_REFUSED) {
        return Some(Says::VersionNotAllowed);
    }
    if has(DISK_FULL) {
        return Some(Says::DiskFull);
    }
    if has(CONVERSATION_GONE) || cause::is_conversation_missing(said) {
        return Some(Says::ConversationGone);
    }
    // Before the sign-in: a refusal may mention an account.
    if has(REFUSED) {
        return Some(Says::Refused);
    }
    if has(LIMIT) {
        return Some(Says::Limit);
    }
    if has(SIGNED_OUT) || says_401(&lowered) {
        return Some(Says::SignedOut);
    }
    if has(PASSING) || recovery::is_transient(said) {
        return Some(Says::Passing);
    }
    // The provider will not take this request, whatever is wrong with it.
    if lowered.contains("invalid_request_error") || lowered.contains("api error: 400") {
        return Some(Says::Refused);
    }
    None
}

fn says_401(lowered: &str) -> bool {
    ["status 401", "http 401", "api error: 401", "(code 401)"]
        .iter()
        .any(|word| lowered.contains(word))
}

fn end(says: Says, said: &str, now: Timestamp) -> End {
    let detail = detail(said);
    match says {
        Says::VersionNotAllowed => End::Unavailable {
            problem: CrewProblem::VersionNotAllowed,
            detail,
        },
        Says::SignedOut => End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail,
        },
        Says::Limit => End::Limit {
            until: reset_of(said, now, &jiff::tz::TimeZone::system()),
            detail,
        },
        Says::Refused => End::Refused { detail },
        Says::ConversationGone => End::ConversationGone {
            detail: format!("its conversation could not be resumed: {detail}"),
        },
        Says::DiskFull => End::Exited { detail },
        Says::Passing => End::Transient { detail },
    }
}

/// A turn that failed with `said`.
pub(super) fn of_turn(said: &str) -> End {
    let now = Timestamp::now();
    match says(said) {
        Some(says) => end(says, said, now),
        None => End::Transient {
            detail: detail(said),
        },
    }
}

/// A turn that ended well on one line that is really a sign-in, limit or refusal message in the
/// program's own words ("Not logged in · Please run /login"); `None` for an answer, also one
/// that only mentions such a thing.
pub(super) fn of_answer(said: &str) -> Option<End> {
    let said = said.trim();
    if said.lines().count() > 1 || said.chars().count() > MAX_LINE_CHARS {
        return None;
    }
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
        "appears to violate our usage policy",
        "flagged for possible cybersecurity",
        VERSION_REFUSED,
    ]
    .iter()
    .any(|phrase| lowered.contains(phrase))
        || lowered.starts_with("api error");
    if !is_own_words {
        return None;
    }
    Some(of_turn(said))
}

/// A program that ended on its own with `status`, `said` being what it wrote to say why (its
/// errors, its last complaint). `has_started`: it had a conversation to go on with.
pub(super) fn of_exit(status: &str, said: &str, has_started: bool) -> End {
    let now = Timestamp::now();
    match says(said) {
        Some(says) => end(says, said, now),
        None => {
            let why = cause::reason(said);
            let detail = match why {
                Some(why) => format!("it ended ({status}): {why}"),
                None => format!("it ended ({status})"),
            };
            if has_started {
                End::Exited { detail }
            } else {
                End::CannotStart { detail }
            }
        }
    }
}

/// What kept a run from getting going: its worktree, Linux or program.
pub(super) fn of_start(said: &str) -> End {
    let now = Timestamp::now();
    match says(said) {
        Some(Says::Passing) | None => End::CannotStart {
            detail: detail(said),
        },
        Some(says) => end(says, said, now),
    }
}

/// A Codex turn's error as its app server says it: a code, when there is one, before the words.
pub(super) fn of_codex(message: &str, info: &Value, extra: &str) -> End {
    let said = if extra.is_empty() {
        message.to_owned()
    } else {
        format!("{message}\n{extra}")
    };
    let detail = detail(message);
    let code = info.as_str().or_else(|| {
        info.as_object()
            .and_then(|fields| fields.keys().next().map(String::as_str))
    });
    let status = info
        .as_object()
        .and_then(|fields| fields.values().next())
        .and_then(|fields| fields.get("httpStatusCode"))
        .and_then(Value::as_u64);
    match code {
        Some("usageLimitExceeded") => end(Says::Limit, &said, Timestamp::now()),
        Some("cyberPolicy" | "misalignmentPolicyViolation" | "contextWindowExceeded") => {
            End::Refused { detail }
        }
        Some("unauthorized") => End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail,
        },
        _ if matches!(status, Some(401 | 403)) => End::Unavailable {
            problem: CrewProblem::SignedOut,
            detail,
        },
        Some(
            "serverOverloaded" | "rateLimitExceeded" | "internalServerError" | "flexUnavailable",
        ) => End::Transient { detail },
        _ => of_turn(&said),
    }
}

/// Whether `said` refuses the service tier a Codex was asked for, rather than the work: the model
/// or the plan does not offer it, or this version does not know it.
pub(super) fn refuses_tier(said: &str) -> bool {
    let lowered = said.to_lowercase();
    ["service_tier", "service tier", "servicetier"]
        .iter()
        .any(|word| lowered.contains(word))
}

/// The words worth showing, in a line or two: an error's own message out of the JSON it may come
/// in, without control characters.
pub(super) fn detail(said: &str) -> String {
    let message = said
        .find('{')
        .and_then(|at| serde_json::from_str::<Value>(said[at..].trim()).ok())
        .and_then(|value| {
            let error = value.get("error").unwrap_or(&value);
            error.get("message")?.as_str().map(str::to_owned)
        });
    let text = message.as_deref().unwrap_or(said);
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(2)
        .collect();
    stream::clean(&lines.join(" "), MAX_DETAIL_CHARS)
}

/// When the limit in `said` resets, if it says so in a way that can be read; a clock time is on
/// `zone`'s clock unless it names its own.
fn reset_of(said: &str, now: Timestamp, zone: &jiff::tz::TimeZone) -> Option<Timestamp> {
    let reset = gemini_reset(said).or_else(|| cause::reset_time(said))?;
    let until = cause::limit_until(Some(&reset), now, zone);
    // What it falls back to when the words cannot be read.
    let unread = cause::limit_until(None, now, zone);
    // The words leave out the seconds (Codex drops them).
    (until != unread && until > now).then(|| until + jiff::SignedDuration::from_mins(1))
}

/// `Your quota will reset after 13h20m5s.`
fn gemini_reset(said: &str) -> Option<String> {
    let (_, after) = said.split_once("reset after ")?;
    let time = after.split_whitespace().next()?;
    Some(format!("in {}", time.trim_end_matches('.')))
}

#[cfg(test)]
#[path = "ends_tests.rs"]
mod tests;
