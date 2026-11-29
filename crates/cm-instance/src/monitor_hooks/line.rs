//! The lines the hook and the chat plugin `cm` write, and what the follower prints. The event
//! file belongs to the user, so everything in it is checked again here: unknown fields, values
//! or sizes make a line count as unreadable rather than being passed on. A rate limit that
//! breaks a rule costs only that limit, not the turn its line reports.

use serde::Deserialize;

const MAX_LINE: usize = 2048;
const MAX_SESSION: usize = 64;
/// Bytes; the daemon cleans the name up to what the server takes.
const MAX_PROJECT: usize = 1024;
/// `$.session.usage().rateLimits` as `cm` copies it (`docs/monitoring-usage.md`).
const MAX_LIMITS: usize = 8;
const MAX_LIMIT_KIND: usize = 64;
/// Claude Code reports 0 to 100, past 100 on an exceeded spend limit.
const MAX_PERCENT: f64 = 10_000.0;
const MAX_REQUESTS: u32 = 100;
const MAX_COST_USD: f64 = 100_000.0;
const MAX_TIMESTAMP: usize = 40;

/// Where the follower is in the event file: the file's inode and the end of the last line.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FollowPosition {
    pub inode: u64,
    pub offset: u64,
}

impl FollowPosition {
    /// The beginning of whichever file is there.
    pub const START: Self = Self {
        inode: 0,
        offset: 0,
    };
}

#[derive(Debug, Clone, PartialEq)]
pub enum FollowOutput {
    /// A line of the event file and the position after it; `None` when it isn't one the hook
    /// or `cm` could have written.
    Line {
        position: FollowPosition,
        line: Option<MonitorLine>,
    },
    /// The file was emptied or replaced; reading goes on from here.
    Moved(FollowPosition),
    /// Nothing new; the follower is still there.
    Keepalive,
}

/// One line of the event file.
#[derive(Debug, Clone, PartialEq)]
pub enum MonitorLine {
    /// A Claude Code event, from the hook or from `cm`.
    Hook(HookLine),
    /// Rate limits, requests and cost, from `cm` only.
    Usage(UsageLine),
}

impl MonitorLine {
    pub fn session(&self) -> &str {
        match self {
            Self::Hook(line) => &line.session,
            Self::Usage(line) => &line.session,
        }
    }

    pub fn source(&self) -> LineSource {
        match self {
            Self::Hook(line) => line.source,
            Self::Usage(_) => LineSource::Cm,
        }
    }

    pub fn at_ms(&self) -> i64 {
        match self {
            Self::Hook(line) => line.at_ms,
            Self::Usage(line) => line.at_ms,
        }
    }
}

/// Who wrote a line: the hook the managed settings run, or the chat plugin (`"src":"cm"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineSource {
    Hook,
    Cm,
}

/// The Claude Code hook events the hook reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum HookEvent {
    SessionStart,
    SessionEnd,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    PostToolUseFailure,
    PermissionRequest,
    Notification,
    Stop,
    StopFailure,
}

/// What a hook line says beyond its event: the kind of tool, or what Claude waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HookKind {
    Editing,
    Running,
    Reading,
    Browsing,
    Delegating,
    Other,
    /// A question for the person (`AskUserQuestion`, `ExitPlanMode`, an MCP form).
    Question,
    Permission,
    /// Claude finished a while ago and nobody typed since.
    Idle,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookLine {
    pub source: LineSource,
    pub event: HookEvent,
    /// Claude Code's session id.
    pub session: String,
    /// The last component of the session's folder as the hook wrote it (not yet cleaned up
    /// for reporting); `None` for the home folder.
    pub project: Option<String>,
    pub kind: Option<HookKind>,
    /// When the hook ran, in milliseconds since 1970 by Linux's clock.
    pub at_ms: i64,
}

/// What `cm` read from `$.session.usage()`: one per finished main turn, and a snapshot when
/// a session starts.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageLine {
    pub session: String,
    /// When `cm` wrote it, in milliseconds since 1970 by Linux's clock.
    pub at_ms: i64,
    /// At most [`MAX_LIMITS`], each `kind` once; those that broke a rule are left out.
    pub limits: Vec<UsageLimit>,
    /// Finished main turns the line stands for: 1 at a turn's end, 0 for a snapshot.
    pub requests: u32,
    /// The turn's estimated cost in US dollars, never negative; `None` when unreadable.
    pub cost_usd: Option<f64>,
}

/// One rate-limit window as Claude Code reported it.
#[derive(Debug, Clone, PartialEq)]
pub struct UsageLimit {
    /// `five_hour`, `seven_day`, a gateway's `spend_limit`, …
    pub kind: String,
    /// 0 or more, at most [`MAX_PERCENT`].
    pub percent_used: f64,
    /// When the window resets: `YYYY-MM-DDTHH:MM:SS`, an optional fraction, then `Z` or an
    /// offset. Only the shape is checked here, not the calendar.
    pub resets_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Hook(WrittenHook),
    Usage(WrittenUsage),
}

#[derive(Deserialize)]
enum Cm {
    #[serde(rename = "cm")]
    Cm,
}

#[derive(Deserialize)]
enum UsageEvent {
    Usage,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenHook {
    v: u32,
    src: Option<Cm>,
    event: HookEvent,
    session: String,
    project: Option<String>,
    kind: Option<HookKind>,
    at: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WrittenUsage {
    v: u32,
    #[expect(dead_code, reason = "only `cm` writes usage")]
    src: Cm,
    #[expect(dead_code, reason = "the line's kind")]
    event: UsageEvent,
    session: String,
    at: i64,
    limits: Vec<WrittenEntry>,
    requests: u32,
    cost_usd: Option<f64>,
}

/// A `limits` entry, which may not be a limit.
#[derive(Deserialize)]
#[serde(untagged)]
enum WrittenEntry {
    Limit(WrittenLimit),
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct WrittenLimit {
    kind: String,
    percent_used: f64,
    resets_at: Option<String>,
}

/// A line of the event file, if it is one the hook or `cm` could have written.
pub(crate) fn parse_line(text: &str) -> Option<MonitorLine> {
    if text.len() > MAX_LINE {
        return None;
    }
    match serde_json::from_str(text).ok()? {
        Written::Hook(written) => hook_line(written).map(MonitorLine::Hook),
        Written::Usage(written) => usage_line(written).map(MonitorLine::Usage),
    }
}

fn hook_line(written: WrittenHook) -> Option<HookLine> {
    let is_valid = written.v == 1 && written.at > 0 && is_session(&written.session);
    is_valid.then_some(HookLine {
        source: match written.src {
            Some(Cm::Cm) => LineSource::Cm,
            None => LineSource::Hook,
        },
        event: written.event,
        session: written.session,
        // An odd folder name costs the name, not the line.
        project: written
            .project
            .filter(|project| project.len() <= MAX_PROJECT),
        kind: written.kind,
        at_ms: written.at,
    })
}

fn usage_line(written: WrittenUsage) -> Option<UsageLine> {
    let is_valid = written.v == 1
        && written.at > 0
        && is_session(&written.session)
        && written.requests <= MAX_REQUESTS
        && written
            .cost_usd
            .is_none_or(|cost| is_amount(cost, MAX_COST_USD));
    if !is_valid {
        return None;
    }
    // Like `cm`: the first valid ones, up to the most it writes, and the first of each kind.
    let mut limits: Vec<UsageLimit> = Vec::new();
    for entry in written.limits {
        if limits.len() == MAX_LIMITS {
            break;
        }
        let WrittenEntry::Limit(limit) = entry else {
            continue;
        };
        let is_valid = is_token(&limit.kind, MAX_LIMIT_KIND)
            && is_amount(limit.percent_used, MAX_PERCENT)
            && limit.resets_at.as_deref().is_none_or(is_timestamp)
            && limits.iter().all(|seen| seen.kind != limit.kind);
        if !is_valid {
            continue;
        }
        limits.push(UsageLimit {
            kind: limit.kind,
            percent_used: limit.percent_used,
            resets_at: limit.resets_at,
        });
    }
    Some(UsageLine {
        session: written.session,
        at_ms: written.at,
        limits,
        requests: written.requests,
        cost_usd: written.cost_usd,
    })
}

/// One line the follower printed; `None` for anything it would not print.
pub(crate) fn parse_output(text: &str) -> Option<FollowOutput> {
    if text == "K" {
        return Some(FollowOutput::Keepalive);
    }
    let (tag, rest) = text.split_once(' ')?;
    match tag {
        "P" => {
            let (inode, offset) = rest.split_once(' ')?;
            Some(FollowOutput::Moved(position(inode, offset)?))
        }
        "L" => {
            let mut parts = rest.splitn(3, ' ');
            let position = position(parts.next()?, parts.next()?)?;
            Some(FollowOutput::Line {
                position,
                line: parse_line(parts.next()?),
            })
        }
        _ => None,
    }
}

fn position(inode: &str, offset: &str) -> Option<FollowPosition> {
    Some(FollowPosition {
        inode: inode.parse().ok()?,
        offset: offset.parse().ok()?,
    })
}

fn is_session(text: &str) -> bool {
    is_token(text, MAX_SESSION)
}

fn is_token(text: &str, limit: usize) -> bool {
    (1..=limit).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
}

fn is_amount(value: f64, limit: f64) -> bool {
    value.is_finite() && (0.0..=limit).contains(&value)
}

/// `YYYY-MM-DDTHH:MM:SS`, then `.` and 1 to 9 digits or nothing, then `Z`, `±HH:MM` or `±HHMM`.
fn is_timestamp(text: &str) -> bool {
    const SHAPE: &[u8; 19] = b"dddd-dd-ddTdd:dd:dd";
    let bytes = text.as_bytes();
    if bytes.len() > MAX_TIMESTAMP || bytes.len() < SHAPE.len() {
        return false;
    }
    let (date_time, mut rest) = bytes.split_at(SHAPE.len());
    let is_shaped = date_time.iter().zip(SHAPE).all(|(byte, wanted)| {
        if *wanted == b'd' {
            byte.is_ascii_digit()
        } else {
            byte == wanted
        }
    });
    if !is_shaped {
        return false;
    }
    if let Some(fraction) = rest.strip_prefix(b".") {
        let digits = fraction
            .iter()
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        if !(1..=9).contains(&digits) {
            return false;
        }
        rest = &fraction[digits..];
    }
    match rest {
        b"Z" => true,
        [sign, h1, h2, b':', m1, m2] | [sign, h1, h2, m1, m2] if b"+-".contains(sign) => {
            [h1, h2, m1, m2].iter().all(|byte| byte.is_ascii_digit())
        }
        _ => false,
    }
}
