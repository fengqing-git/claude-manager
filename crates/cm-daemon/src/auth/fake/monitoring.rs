//! `/v1/monitoring`: the fake's team-managed seats, and every report it took, body and all.
//!
//! Reports are checked as the real server checks them (backend `docs/api.md` §4.8, its
//! `client/monitoring.rs` and `monitoring/event.rs`), so a client that gets the format wrong
//! fails here too: a request that isn't the expected shape (unknown fields, wrong types), has
//! no `X-CM-Device` or another device's, or carries too much is refused whole; a single event
//! that breaks a rule is dropped alone and counted, as are events for addresses that aren't
//! listed, for other users' accounts, and from outside the time window. Ids already stored
//! are accepted again without being stored twice.
//!
//! Usage readings (`usage`, `docs/monitoring-usage.md`) follow the same rules, each dropped
//! alone when it breaks one of its own. Told to act as a server from before readings, the
//! fake refuses any request that has `usage` as that server does: its body takes no unknown
//! field, and the refusal doesn't say which. Seat plans (`plans`) are taken as in
//! `seat_plans.rs`, and Claude Code versions (`claude`) as in `claude_versions.rs`; told to act
//! as a server from before versions, the fake refuses any request that has `claude` the same
//! way. Told to act as a server from before refusals, it refuses any request whose events have a
//! `category`, and drops the two types it then doesn't know alone.

use std::collections::{HashMap, HashSet};

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::claude_versions::{self, FakeClaudeVersion};
use super::failure::Failure;
use super::http::Reply;
use super::mailbox_proxies::{self, MailboxProxy, PROXY_FLOOR};
use super::mailbox_renewals::{self, MailboxRenewals};
use super::random;
use super::seat_plans::{self, FakeSeatPlan};
use super::session::{Caller, checked_email};
use super::state::{State, normalize_email};

const MAX_EVENTS: usize = 200;
const MAX_USAGE: usize = 200;
const MAX_PRESENT: usize = 200;
const MAX_LIMITS: usize = 8;
const MAX_KIND: usize = 64;
/// Past 100 on an exceeded spend limit.
const MAX_PERCENT: f64 = 10_000.0;
const MAX_REQUESTS: u64 = 1_000;
const MAX_COST: f64 = 100_000.0;
/// Bytes, for addresses in `present` and events.
const MAX_EMAIL_INPUT: usize = 320;
const MAX_SESSION: usize = 64;
const MAX_PROJECT: usize = 128;
const MAX_TIME: usize = 40;
const AHEAD: SignedDuration = SignedDuration::from_mins(5);
const BEHIND: SignedDuration = SignedDuration::from_hours(7 * 24);
/// The types clients send; `client.*` only the server makes.
const TYPES: [&str; 13] = [
    "vm.started",
    "vm.stopped",
    "vm.failed",
    "session.started",
    "session.working",
    "session.waiting",
    "session.idle",
    "session.ended",
    "session.refused",
    "session.refusal_suspected",
    "reporting.interrupted",
    "reporting.resumed",
    "claude.signed_out",
];
/// The types a server from before refusals doesn't know.
const REFUSALS: [&str; 2] = ["session.refused", "session.refusal_suspected"];
const ACTIVITIES: [&str; 7] = [
    "thinking",
    "editing",
    "running",
    "reading",
    "browsing",
    "delegating",
    "other",
];
const REASONS: [&str; 2] = ["permission", "question"];
/// A refusal's category, on `session.refused` alone: `^[a-z0-9][a-z0-9_.-]{0,63}$`.
const MAX_CATEGORY: usize = 64;

pub(super) struct Monitoring {
    salt: String,
    /// Normalized addresses.
    pub(super) mailboxes: Vec<String>,
    /// Listed mailboxes whose monitoring is turned off: not in `hashes`, still in
    /// `restricted`.
    pub(super) unmonitored: Vec<String>,
    /// Users the company lets copy seats (`seatCopyAllowed`), by user id.
    pub(super) copy_allowed: HashSet<String>,
    /// `false` to act as a server from before `restricted`.
    pub(super) sends_restricted: bool,
    /// `true` to answer the list with 404, as a server without one does.
    pub(super) is_list_missing: bool,
    pub(super) refresh_seconds: u64,
    pub(super) reports: Vec<FakeMonitoringReport>,
    /// The ids of the events stored so far.
    stored: HashSet<Uuid>,
    /// The ids of the usage readings stored so far.
    usage_stored: HashSet<Uuid>,
    /// `false` to act as a server from before usage readings.
    pub(super) takes_usage: bool,
    /// `false` to act as a server from before Claude Code versions.
    pub(super) takes_claude: bool,
    /// `false` to act as a server from before refusals.
    pub(super) takes_refusals: bool,
    /// Reports with readings whose answer is lost after they were stored, as when the
    /// connection drops on the way back.
    pub(super) lost_answers: usize,
    /// The company's proxies, by mailbox (`mailbox_proxies.rs`).
    pub(super) proxies: HashMap<String, MailboxProxy>,
    /// Which user each mailbox is bound to: the first that reported it.
    pub(super) bound: HashMap<String, String>,
    pub(super) proxy_floor: String,
    /// `(mailbox, revision)` for every acknowledgment taken.
    pub(super) acknowledgments: Vec<(String, u64)>,
    /// Mailbox expiry and the reminder (`mailbox_renewals.rs`).
    pub(super) renewals: MailboxRenewals,
    /// Each seat's Claude plan as last reported, by mailbox (`seat_plans.rs`).
    pub(super) plans: HashMap<String, FakeSeatPlan>,
    /// Each seat's Claude Code version as last reported, by mailbox (`claude_versions.rs`).
    pub(super) claude_versions: HashMap<String, FakeClaudeVersion>,
}

impl Default for Monitoring {
    fn default() -> Self {
        Self {
            salt: random::text(b"0123456789abcdef", 64),
            mailboxes: Vec::new(),
            unmonitored: Vec::new(),
            copy_allowed: HashSet::new(),
            sends_restricted: true,
            is_list_missing: false,
            refresh_seconds: 300,
            reports: Vec::new(),
            stored: HashSet::new(),
            usage_stored: HashSet::new(),
            takes_usage: true,
            takes_claude: true,
            takes_refusals: true,
            lost_answers: 0,
            proxies: HashMap::new(),
            bound: HashMap::new(),
            proxy_floor: PROXY_FLOOR.to_owned(),
            acknowledgments: Vec::new(),
            renewals: MailboxRenewals::default(),
            plans: HashMap::new(),
            claude_versions: HashMap::new(),
        }
    }
}

/// A `POST /v1/monitoring/events` the fake took.
#[derive(Debug, Clone, PartialEq)]
pub struct FakeMonitoringReport {
    /// The body as it arrived.
    pub body: String,
    pub present: Vec<String>,
    pub events: Vec<Value>,
    pub accepted: usize,
    pub dropped: usize,
    /// Accepted events stored for the first time (a repeated id is accepted, not stored).
    pub stored: usize,
    /// The usage readings as they arrived, and as for the events.
    pub usage: Vec<Value>,
    pub usage_accepted: usize,
    pub usage_dropped: usize,
    pub usage_stored: usize,
    /// The seat plans as they arrived; empty without `plans`.
    pub plans: Vec<Value>,
    /// The Claude Code versions as they arrived; empty without `claude`.
    pub claude: Vec<Value>,
}

impl FakeMonitoringReport {
    /// The `type` of each event, in order.
    pub fn types(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|event| event["type"].as_str().map(str::to_owned))
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    #[serde(default)]
    present: Vec<String>,
    #[serde(default)]
    events: Vec<Incoming>,
    #[serde(default)]
    usage: Vec<IncomingUsage>,
    /// Checked one by one in `seat_plans.rs`.
    #[serde(default)]
    plans: Vec<Value>,
    /// Checked one by one in `claude_versions.rs`.
    #[serde(default)]
    claude: Vec<Value>,
}

/// One event as a client sends it; anything else in it costs the whole request.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Incoming {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    occurred_at: String,
    email: String,
    account: String,
    #[serde(default)]
    device: Option<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    activity: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    category: Option<String>,
}

/// One usage reading as a client sends it; anything else in it costs the whole request.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IncomingUsage {
    id: String,
    email: String,
    account: String,
    #[serde(default)]
    device: Option<String>,
    session: String,
    at: String,
    limits: Vec<IncomingLimit>,
    requests: u64,
    #[serde(default)]
    cost_usd: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct IncomingLimit {
    kind: String,
    percent_used: f64,
    #[serde(default)]
    resets_at: Option<String>,
}

/// An event that passed every rule of its own.
struct Valid {
    id: Uuid,
    occurred_at: Timestamp,
    /// `None` when it is not an address at all.
    email: Option<String>,
    account: String,
}

/// The list for `caller`: `restricted` names every listed mailbox, monitored or not, unless
/// the company lets this user copy seats; then it is empty.
pub(super) fn list(state: &State, caller: &Caller) -> Result<Reply, Failure> {
    let monitoring = &state.monitoring;
    if monitoring.is_list_missing {
        return Err(Failure::not_found());
    }
    let hashed = |emails: &[String]| -> Vec<String> {
        emails
            .iter()
            .map(|email| hash(&monitoring.salt, email))
            .collect()
    };
    let mut answer = serde_json::json!({
        "salt": monitoring.salt,
        "hashes": hashed(&monitoring.mailboxes),
        "refreshSeconds": monitoring.refresh_seconds,
    });
    if monitoring.sends_restricted {
        let restricted = if monitoring.copy_allowed.contains(&caller.user_id) {
            Vec::new()
        } else {
            let mut every = hashed(&monitoring.mailboxes);
            every.extend(hashed(&monitoring.unmonitored));
            every
        };
        answer["restricted"] = restricted.into();
    }
    Reply::json(&answer)
}

pub(super) fn report(
    state: &mut State,
    caller: &Caller,
    device: Option<&str>,
    version: Option<&str>,
    raw: &[u8],
) -> Result<Reply, Failure> {
    const SHAPE: &str = "the request body does not have the expected fields and types";
    let value: Value = serde_json::from_slice(raw)
        .map_err(|_| Failure::invalid("the request body is not JSON"))?;
    if (!state.monitoring.takes_usage && value.get("usage").is_some())
        || (!state.monitoring.takes_claude && value.get("claude").is_some())
        || (!state.monitoring.takes_refusals && has_category(&value))
    {
        return Err(Failure::invalid(SHAPE));
    }
    let body: Body = serde_json::from_value(value.clone()).map_err(|_| Failure::invalid(SHAPE))?;
    check_device(state, caller, device)?;
    if body.events.len() > MAX_EVENTS {
        return Err(Failure::invalid(format!(
            "send at most {MAX_EVENTS} events at once"
        )));
    }
    if body.usage.len() > MAX_USAGE {
        return Err(Failure::invalid(format!(
            "send at most {MAX_USAGE} usage readings at once"
        )));
    }
    if body.present.len() > MAX_PRESENT {
        return Err(Failure::invalid(format!(
            "present lists at most {MAX_PRESENT} addresses"
        )));
    }
    if let Some(index) = body
        .present
        .iter()
        .position(|email| email.len() > MAX_EMAIL_INPUT)
    {
        return Err(Failure::invalid(format!("present[{index}] is too long")));
    }
    seat_plans::check(&body.plans, &body.present)?;
    claude_versions::check(&body.claude, &body.present)?;
    let accounts: HashSet<String> = state
        .user(&caller.user_id)
        .map(|user| {
            user.accounts
                .iter()
                .map(|account| account.id.clone())
                .collect()
        })
        .unwrap_or_default();
    let now = state.now();
    let monitoring = &mut state.monitoring;
    let listed: HashSet<&String> = monitoring.mailboxes.iter().collect();
    let (mut accepted, mut stored) = (0, 0);
    let is_taken = |valid: &Valid| {
        valid
            .email
            .as_ref()
            .is_some_and(|email| listed.contains(email))
            && accounts.contains(&valid.account)
            && valid.occurred_at <= now + AHEAD
            && valid.occurred_at >= now - BEHIND
    };
    let knows_refusals = monitoring.takes_refusals;
    let known = body
        .events
        .iter()
        .filter(|event| knows_refusals || !REFUSALS.contains(&event.kind.as_str()));
    for event in known.filter_map(|event| validate(event).ok()) {
        if !is_taken(&event) {
            continue;
        }
        accepted += 1;
        if monitoring.stored.insert(event.id) {
            stored += 1;
        }
    }
    let (mut usage_accepted, mut usage_stored) = (0, 0);
    for reading in body
        .usage
        .iter()
        .filter_map(|usage| validate_usage(usage).ok())
    {
        if !is_taken(&reading) {
            continue;
        }
        usage_accepted += 1;
        if monitoring.usage_stored.insert(reading.id) {
            usage_stored += 1;
        }
    }
    let dropped = body.events.len() - accepted;
    let usage_dropped = body.usage.len() - usage_accepted;
    let is_lost = !body.usage.is_empty() && monitoring.lost_answers > 0;
    if is_lost {
        monitoring.lost_answers -= 1;
    }
    let events = value["events"].as_array().cloned().unwrap_or_default();
    let usage = value["usage"].as_array().cloned().unwrap_or_default();
    monitoring.reports.push(FakeMonitoringReport {
        body: String::from_utf8_lossy(raw).into_owned(),
        present: body.present.clone(),
        events,
        accepted,
        dropped,
        stored,
        usage,
        usage_accepted,
        usage_dropped,
        usage_stored,
        plans: body.plans.clone(),
        claude: body.claude.clone(),
    });
    if is_lost {
        return Err(Failure::internal("the answer was lost on its way"));
    }
    let mut answer = serde_json::json!({ "accepted": accepted, "dropped": dropped });
    if let Some(offers) = mailbox_proxies::offers(state, caller, &body.present, version) {
        answer["proxies"] = Value::Array(offers);
    }
    // After the line above, which binds the seats to the caller.
    seat_plans::take(state, caller, &body.present, &body.plans);
    claude_versions::take(state, caller, &body.present, &body.claude);
    if let Some((renewals, reminder)) = mailbox_renewals::due(state, caller, &body.present, version)
    {
        answer["renewals"] = renewals;
        answer["reminder"] = reminder;
    }
    if value.get("usage").is_some() {
        answer["usage"] = serde_json::json!({
            "accepted": usage_accepted,
            "dropped": usage_dropped,
        });
    }
    Reply::json(&answer)
}

fn has_category(body: &Value) -> bool {
    body["events"]
        .as_array()
        .is_some_and(|events| events.iter().any(|event| event.get("category").is_some()))
}

/// `X-CM-Device` must be the device the caller's session signed in on.
fn check_device(state: &State, caller: &Caller, device: Option<&str>) -> Result<(), Failure> {
    let device = device
        .and_then(|device| Uuid::parse_str(device.trim()).ok())
        .ok_or_else(|| Failure::invalid("the X-CM-Device header must be the device's UUID"))?;
    let signed_in_on = state
        .sessions
        .get(&caller.session_id)
        .and_then(|session| Uuid::parse_str(&session.device).ok());
    if signed_in_on != Some(device) {
        return Err(Failure::invalid(
            "X-CM-Device is not the device of this session",
        ));
    }
    Ok(())
}

/// How the server hashes a listed address: `sha256(salt + ":" + address)`, lowercase hex.
pub(super) fn hash(salt: &str, email: &str) -> String {
    Sha256::digest(format!("{salt}:{}", normalize_email(email)).as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Monitoring {
    pub(super) fn salt(&self) -> &str {
        &self.salt
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Required,
    Optional,
    Never,
}

/// Which of `session`, `project`, `activity`, `reason` and `category` a type carries.
fn shape(kind: &str) -> [Field; 5] {
    use Field::{Never, Optional, Required};
    match kind {
        "session.started" | "session.idle" | "session.ended" | "session.refusal_suspected" => {
            [Required, Optional, Never, Never, Never]
        }
        "session.working" => [Required, Optional, Required, Never, Never],
        "session.waiting" => [Required, Optional, Never, Required, Never],
        "session.refused" => [Required, Optional, Never, Never, Optional],
        "reporting.interrupted" => [Optional, Optional, Never, Never, Never],
        _ => [Never, Never, Never, Never, Never],
    }
}

/// Exactly the shape, nothing trimmed or lowered.
fn is_category(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=MAX_CATEGORY).contains(&bytes.len())
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(byte))
}

/// The event's own rules; the field that broke one.
fn validate(event: &Incoming) -> Result<Valid, &'static str> {
    let id = uuid(&event.id).ok_or("id")?;
    if !TYPES.contains(&event.kind.as_str()) {
        return Err("type");
    }
    let occurred_at = Some(&event.occurred_at)
        .filter(|text| text.len() <= MAX_TIME)
        .and_then(|text| text.parse::<Timestamp>().ok())
        .ok_or("occurredAt")?;
    if event.email.len() > MAX_EMAIL_INPUT {
        return Err("email");
    }
    uuid(&event.account).ok_or("account")?;
    if event
        .device
        .as_deref()
        .is_some_and(|device| uuid(device).is_none())
    {
        return Err("device");
    }
    let [session, project, activity, reason, category] = shape(&event.kind);
    if event
        .session
        .as_deref()
        .is_some_and(|text| !is_session(text))
    {
        return Err("session");
    }
    // A folder name the server can't keep only loses the name.
    let kept_project = event.project.as_deref().filter(|text| is_project(text));
    let is_known =
        |value: Option<&str>, known: &[&str]| value.is_none_or(|text| known.contains(&text));
    if !is_known(event.activity.as_deref(), &ACTIVITIES) {
        return Err("activity");
    }
    if !is_known(event.reason.as_deref(), &REASONS) {
        return Err("reason");
    }
    if event
        .category
        .as_deref()
        .is_some_and(|text| !is_category(text))
    {
        return Err("category");
    }
    for (name, rule, is_given) in [
        ("session", session, event.session.is_some()),
        ("project", project, kept_project.is_some()),
        ("activity", activity, event.activity.is_some()),
        ("reason", reason, event.reason.is_some()),
        ("category", category, event.category.is_some()),
    ] {
        match (rule, is_given) {
            (Field::Required, false) | (Field::Never, true) => return Err(name),
            _ => {}
        }
    }
    Ok(Valid {
        id,
        occurred_at,
        email: checked_email(&event.email).ok(),
        account: event.account.clone(),
    })
}

/// A usage reading's own rules; the field that broke one.
fn validate_usage(usage: &IncomingUsage) -> Result<Valid, &'static str> {
    let id = uuid(&usage.id).ok_or("id")?;
    let at = timestamp(&usage.at).ok_or("at")?;
    if usage.email.len() > MAX_EMAIL_INPUT {
        return Err("email");
    }
    uuid(&usage.account).ok_or("account")?;
    if usage
        .device
        .as_deref()
        .is_some_and(|device| uuid(device).is_none())
    {
        return Err("device");
    }
    if !is_session(&usage.session) {
        return Err("session");
    }
    if usage.limits.len() > MAX_LIMITS {
        return Err("limits");
    }
    for limit in &usage.limits {
        let is_kind = (1..=MAX_KIND).contains(&limit.kind.len())
            && limit.kind.bytes().all(|byte| byte.is_ascii_graphic());
        if !is_kind {
            return Err("limits.kind");
        }
        if !(0.0..=MAX_PERCENT).contains(&limit.percent_used) {
            return Err("limits.percentUsed");
        }
        if limit
            .resets_at
            .as_deref()
            .is_some_and(|text| timestamp(text).is_none())
        {
            return Err("limits.resetsAt");
        }
    }
    if usage.requests > MAX_REQUESTS {
        return Err("requests");
    }
    if usage
        .cost_usd
        .is_some_and(|cost| !(0.0..=MAX_COST).contains(&cost))
    {
        return Err("costUsd");
    }
    Ok(Valid {
        id,
        occurred_at: at,
        email: checked_email(&usage.email).ok(),
        account: usage.account.clone(),
    })
}

fn timestamp(text: &str) -> Option<Timestamp> {
    Some(text)
        .filter(|text| text.len() <= MAX_TIME)
        .and_then(|text| text.parse::<Timestamp>().ok())
}

fn uuid(text: &str) -> Option<Uuid> {
    Uuid::parse_str(text)
        .ok()
        .filter(|id| !id.is_nil() && text.len() == 36)
}

/// 1–64 visible ASCII characters.
fn is_session(text: &str) -> bool {
    (1..=MAX_SESSION).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_graphic())
}

/// 1–128 characters, no separators, control or disguising characters, not `.` or `..`.
fn is_project(text: &str) -> bool {
    (1..=MAX_PROJECT).contains(&text.chars().count())
        && text != "."
        && text != ".."
        && !text.chars().any(|character| {
            matches!(
                character,
                '/' | '\\'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2060}'..='\u{2069}'
                    | '\u{FEFF}'
            ) || character.is_control()
        })
}
