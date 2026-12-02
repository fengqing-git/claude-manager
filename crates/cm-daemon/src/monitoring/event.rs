//! The events of a monitored seat, in the shape the server stores and passes to receivers,
//! its usage readings (`docs/monitoring-usage.md`), which only the server keeps, and
//! `POST /v1/monitoring/events`, which carries both and the seats' plans (`plans.rs`).

use cm_instance::UsageLine;
use cm_model::InstanceId;
use cm_proto::ApiError;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Number;
use uuid::Uuid;

use super::plans::WirePlan;
use super::versions::WireVersion;

pub(crate) const PATH: &str = "/v1/monitoring/events";
/// The server takes at most this many events and usage readings, in at most `MAX_BODY`
/// bytes, per request.
pub(crate) const MAX_EVENTS: usize = 200;
pub(crate) const MAX_USAGE: usize = 200;
pub(crate) const MAX_BODY: usize = 64 * 1024;
/// And at most this many addresses in `present`, each of at most `MAX_EMAIL` bytes; more
/// would cost the whole request.
const MAX_PRESENT: usize = 200;
const MAX_EMAIL: usize = 320;
/// The server takes project names of 1 to 128 characters.
const MAX_PROJECT: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum EventType {
    #[serde(rename = "vm.started")]
    VmStarted,
    #[serde(rename = "vm.stopped")]
    VmStopped,
    #[serde(rename = "vm.failed")]
    VmFailed,
    #[serde(rename = "session.started")]
    SessionStarted,
    #[serde(rename = "session.working")]
    SessionWorking,
    #[serde(rename = "session.waiting")]
    SessionWaiting,
    #[serde(rename = "session.idle")]
    SessionIdle,
    #[serde(rename = "session.ended")]
    SessionEnded,
    /// The API's safeguards ended a turn; it carries the category.
    #[serde(rename = "session.refused")]
    SessionRefused,
    /// Claude Code switched the model by itself, as it does after a refusal.
    #[serde(rename = "session.refusal_suspected")]
    SessionRefusalSuspected,
    #[serde(rename = "reporting.interrupted")]
    ReportingInterrupted,
    #[serde(rename = "reporting.resumed")]
    ReportingResumed,
    #[serde(rename = "claude.signed_out")]
    ClaudeSignedOut,
}

/// What kind of work Claude is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Activity {
    /// A prompt arrived and no tool runs yet.
    Thinking,
    Editing,
    Running,
    Reading,
    Browsing,
    Delegating,
    Other,
}

/// What Claude waits for the person to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Reason {
    Permission,
    Question,
}

/// Something to report about an account, before it is addressed to its seat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) kind: EventType,
    pub(crate) session: Option<String>,
    pub(crate) project: Option<String>,
    pub(crate) activity: Option<Activity>,
    pub(crate) reason: Option<Reason>,
    /// A refusal's category, already in the server's shape; sent on `session.refused` alone.
    pub(crate) category: Option<String>,
    /// When it happened, if not now.
    pub(crate) at: Option<Timestamp>,
}

impl Report {
    pub(crate) fn new(kind: EventType) -> Self {
        Self {
            kind,
            session: None,
            project: None,
            activity: None,
            reason: None,
            category: None,
            at: None,
        }
    }

    pub(crate) fn about(kind: EventType, session: Option<&str>, project: Option<&str>) -> Self {
        Self {
            session: session.map(str::to_owned),
            project: project.and_then(project_name),
            ..Self::new(kind)
        }
    }

    pub(crate) fn with_activity(mut self, activity: Activity) -> Self {
        self.activity = Some(activity);
        self
    }

    pub(crate) fn with_reason(mut self, reason: Reason) -> Self {
        self.reason = Some(reason);
        self
    }

    pub(crate) fn with_category(mut self, category: Option<&str>) -> Self {
        self.category = category.map(str::to_owned);
        self
    }

    pub(crate) fn at(mut self, at: Timestamp) -> Self {
        self.at = Some(at);
        self
    }
}

/// One event as it travels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireEvent {
    /// Made here; the server and receivers drop repeats by it.
    pub(crate) id: Uuid,
    #[serde(rename = "type")]
    pub(crate) kind: EventType,
    #[serde(with = "milliseconds")]
    pub(crate) occurred_at: Timestamp,
    pub(crate) email: String,
    pub(crate) account: InstanceId,
    pub(crate) device: String,
    pub(crate) session: Option<String>,
    pub(crate) project: Option<String>,
    pub(crate) activity: Option<Activity>,
    pub(crate) reason: Option<Reason>,
    /// `Some` on `session.refused` alone, where `null` means the API gave none; no other type
    /// has the field, so their JSON is as it always was.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "given"
    )]
    pub(crate) category: Option<Option<String>>,
}

impl WireEvent {
    pub(crate) fn new(report: Report, email: &str, account: InstanceId, device: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: report.kind,
            occurred_at: report.at.unwrap_or_else(Timestamp::now),
            email: email.to_owned(),
            account,
            device: device.to_owned(),
            session: report.session,
            project: report.project,
            activity: report.activity,
            reason: report.reason,
            category: (report.kind == EventType::SessionRefused).then_some(report.category),
        }
    }

    /// As a server from before refusals takes it: it drops a type it doesn't know by itself,
    /// but refuses the whole request for a field.
    pub(crate) fn without_category(&self) -> Self {
        Self {
            category: None,
            ..self.clone()
        }
    }
}

/// A field that is there, even as `null`.
fn given<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

/// How much of Claude's limits a seat used and what a turn cost, as `cm` read it at the end
/// of a turn (or when a session started), before it is addressed to its seat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) session: String,
    pub(crate) at: Timestamp,
    pub(crate) limits: Vec<Limit>,
    /// Main turns finished: 1 at the end of a turn, 0 for a reading when a session starts.
    pub(crate) requests: u32,
    /// The turn's cost as Claude Code estimates it from API prices; `None` when unknown.
    pub(crate) cost_usd: Option<Number>,
}

impl Reading {
    /// What `cm` wrote, as happening at `at`. A reset time that isn't a real time costs the
    /// time, not the reading; the others go in UTC.
    pub(crate) fn from_line(line: &UsageLine, at: Timestamp) -> Self {
        let limits = line
            .limits
            .iter()
            .filter_map(|limit| {
                Some(Limit {
                    kind: limit.kind.clone(),
                    percent_used: number(limit.percent_used)?,
                    resets_at: limit
                        .resets_at
                        .as_deref()
                        .and_then(|text| text.parse::<Timestamp>().ok())
                        .map(|at| at.to_string()),
                })
            })
            .collect();
        Self {
            session: line.session.clone(),
            at,
            limits,
            requests: line.requests,
            cost_usd: line.cost_usd.and_then(number),
        }
    }
}

/// One of Claude's limits (the 5-hour or the 7-day one, say).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Limit {
    pub(crate) kind: String,
    pub(crate) percent_used: Number,
    pub(crate) resets_at: Option<String>,
}

/// A usage reading as it travels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WireUsage {
    /// Made here when the reading is queued and kept with it, so the server, which drops
    /// repeats by it, counts a reading sent again once.
    pub(crate) id: Uuid,
    pub(crate) email: String,
    pub(crate) account: InstanceId,
    pub(crate) device: String,
    pub(crate) session: String,
    #[serde(with = "milliseconds")]
    pub(crate) at: Timestamp,
    pub(crate) limits: Vec<Limit>,
    pub(crate) requests: u32,
    pub(crate) cost_usd: Option<Number>,
}

impl WireUsage {
    pub(crate) fn new(reading: Reading, email: &str, account: InstanceId, device: &str) -> Self {
        Self {
            id: Uuid::new_v4(),
            email: email.to_owned(),
            account,
            device: device.to_owned(),
            session: reading.session,
            at: reading.at,
            limits: reading.limits,
            requests: reading.requests,
            cost_usd: reading.cost_usd,
        }
    }
}

/// `value` as JSON writes it most simply: `42` rather than `42.0`, so a server that reads a
/// whole number takes it; `None` when it isn't finite.
pub(crate) fn number(value: f64) -> Option<Number> {
    // Within ±2^53 every whole f64 is exactly an i64.
    const EXACT: f64 = 9_007_199_254_740_992.0;
    if value.fract() == 0.0 && value.abs() <= EXACT {
        #[allow(clippy::cast_possible_truncation)]
        return Some(Number::from(value as i64));
    }
    Number::from_f64(value)
}

/// A folder name as the server takes it: without separators, control characters and the
/// invisible ones that can disguise text, trimmed, at most 128 characters; `None` when
/// nothing usable is left. One name the server refuses would cost the whole request.
pub(crate) fn project_name(raw: &str) -> Option<String> {
    let kept: String = raw
        .chars()
        .filter(|&character| !is_refused(character))
        .collect();
    let name: String = kept.trim().chars().take(MAX_PROJECT).collect();
    let name = name.trim_end();
    (!name.is_empty() && name != "." && name != "..").then(|| name.to_owned())
}

fn is_refused(character: char) -> bool {
    matches!(
        character,
        '/' | '\\'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    ) || character.is_control()
}

#[derive(Serialize)]
struct Body<'a> {
    present: Vec<&'a String>,
    /// Left out when empty, which is most of the time.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    plans: Vec<&'a WirePlan>,
    /// The seats' Claude Code versions; left out when empty, like `plans`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    claude: Vec<&'a WireVersion>,
    events: Vec<&'a WireEvent>,
    /// Left out when empty: a server from before usage refuses the whole request for it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    usage: Vec<&'a WireUsage>,
}

/// What `usage` and `plans` add to a body around their entries.
const USAGE_ENVELOPE: usize = r#","usage":[]"#.len();
const PLANS_ENVELOPE: usize = r#","plans":[]"#.len();
const CLAUDE_ENVELOPE: usize = r#","claude":[]"#.len();

/// The server's answer; `usage` only when the request had readings.
#[derive(Debug, Deserialize)]
pub(crate) struct Answer {
    #[serde(default)]
    pub(crate) accepted: u64,
    #[serde(default)]
    pub(crate) dropped: u64,
    #[serde(default)]
    pub(crate) usage: Option<Counts>,
}

/// The counts in an answer's bytes; whatever else it holds (the company's proxies) is read
/// apart, so a malformed one never costs the events.
pub(crate) fn answer(bytes: &[u8]) -> Result<Answer, ApiError> {
    serde_json::from_slice(bytes).map_err(|_| {
        ApiError::internal("the server's answer to the monitoring report was not understood")
    })
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct Counts {
    #[serde(default)]
    pub(crate) accepted: u64,
    #[serde(default)]
    pub(crate) dropped: u64,
}

/// One request: the seats tracked (as many as the server takes), the plans and Claude Code
/// versions due for those seats, the oldest events that fit and, in the room left, the oldest
/// usage readings.
pub(crate) struct Batch {
    pub(crate) body: serde_json::Value,
    /// The seat addresses it lists.
    pub(crate) present: Vec<String>,
    /// The plans it carries.
    pub(crate) plans: Vec<WirePlan>,
    /// The versions it carries.
    pub(crate) claude: Vec<WireVersion>,
    pub(crate) ids: Vec<Uuid>,
    /// The refusals among the events.
    pub(crate) refusals: usize,
    /// The usage readings it carries.
    pub(crate) usage: Vec<Uuid>,
}

pub(crate) fn batch<'a>(
    present: &[String],
    plans: &[WirePlan],
    claude: &[WireVersion],
    waiting: impl IntoIterator<Item = &'a WireEvent>,
    readings: impl IntoIterator<Item = &'a WireUsage>,
) -> Batch {
    let present: Vec<&String> = present
        .iter()
        .filter(|email| email.len() <= MAX_EMAIL)
        .take(MAX_PRESENT)
        .collect();
    let envelope = serde_json::to_vec(&Body {
        present: present.clone(),
        plans: Vec::new(),
        claude: Vec::new(),
        events: Vec::new(),
        usage: Vec::new(),
    })
    .map_or(0, |bytes| bytes.len());
    let mut size = envelope + PLANS_ENVELOPE;
    // The server refuses the whole request for more entries than `present`, and skips one
    // for a seat not in it.
    let plans = fitting(
        plans.iter().filter(|plan| present.contains(&&plan.email)),
        present.len(),
        &mut size,
    );
    size += CLAUDE_ENVELOPE;
    let claude = fitting(
        claude
            .iter()
            .filter(|entry| present.contains(&&entry.email)),
        present.len(),
        &mut size,
    );
    let events = fitting(waiting, MAX_EVENTS, &mut size);
    size += USAGE_ENVELOPE;
    let usage = fitting(readings, MAX_USAGE, &mut size);
    let ids = events.iter().map(|event| event.id).collect();
    let refusals = events
        .iter()
        .filter(|event| event.kind == EventType::SessionRefused)
        .count();
    let usage_ids = usage.iter().map(|reading| reading.id).collect();
    let listed = present.iter().map(|email| (*email).clone()).collect();
    let sent_plans = plans.iter().map(|plan| (*plan).clone()).collect();
    let sent_claude = claude.iter().map(|entry| (*entry).clone()).collect();
    let body = serde_json::to_value(Body {
        present,
        plans,
        claude,
        events,
        usage,
    })
    .expect("events serialize");
    Batch {
        body,
        present: listed,
        plans: sent_plans,
        claude: sent_claude,
        ids,
        refusals,
        usage: usage_ids,
    }
}

/// The oldest of `waiting`, up to `most` and while the body stays within `MAX_BODY`.
fn fitting<'a, T: Serialize>(
    waiting: impl IntoIterator<Item = &'a T>,
    most: usize,
    size: &mut usize,
) -> Vec<&'a T> {
    let mut taken = Vec::new();
    for item in waiting {
        let length = serde_json::to_vec(item).map_or(MAX_BODY, |bytes| bytes.len()) + 1;
        if taken.len() == most || *size + length > MAX_BODY {
            break;
        }
        *size += length;
        taken.push(item);
    }
    taken
}

/// `2026-11-14T08:00:00.123Z`: UTC to the millisecond, as the server reads it.
mod milliseconds {
    use jiff::Timestamp;
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        at: &Timestamp,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&at.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Timestamp, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::UsageLimit;

    use super::*;

    fn event(kind: EventType) -> WireEvent {
        let account: InstanceId = "0190f3a2-7c1e-7b3a-9e44-5c2d1a0b9f80".parse().unwrap();
        let report = Report::about(kind, Some("s-1"), Some("my-app"))
            .with_activity(Activity::Editing)
            .at(Timestamp::from_millisecond(1_794_643_200_123).unwrap());
        WireEvent::new(report, "dev@example.com", account, "device-1")
    }

    #[test]
    fn events_have_the_designed_wire_shape() {
        let event = event(EventType::SessionWorking);
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["type"], "session.working");
        assert_eq!(value["occurredAt"], "2026-11-14T08:00:00.123Z");
        assert_eq!(value["email"], "dev@example.com");
        assert_eq!(value["account"], "0190f3a2-7c1e-7b3a-9e44-5c2d1a0b9f80");
        assert_eq!(value["device"], "device-1");
        assert_eq!(value["session"], "s-1");
        assert_eq!(value["project"], "my-app");
        assert_eq!(value["activity"], "editing");
        assert_eq!(value["reason"], serde_json::Value::Null);
        assert_eq!(value["id"].as_str().unwrap().len(), 36);
        let back: WireEvent = serde_json::from_value(value).unwrap();
        assert_eq!(back, event);
        let started = serde_json::to_value(WireEvent::new(
            Report::new(EventType::VmStarted),
            "dev@example.com",
            back.account,
            "device-1",
        ))
        .unwrap();
        assert_eq!(started["session"], serde_json::Value::Null);
        assert_eq!(started["type"], "vm.started");
        assert_eq!(
            serde_json::to_value(EventType::ClaudeSignedOut).unwrap(),
            "claude.signed_out"
        );
    }

    fn fixed(report: Report) -> WireEvent {
        let account: InstanceId = "0190f3a2-7c1e-7b3a-9e44-5c2d1a0b9f80".parse().unwrap();
        let at = Timestamp::from_millisecond(1_795_334_400_123).unwrap();
        WireEvent {
            id: "0b6c1f2e-5d7a-4c1e-9b8a-2f4d6e8a1c3b".parse().unwrap(),
            ..WireEvent::new(report.at(at), "seat@example.com", account, "device-1")
        }
    }

    const HEAD: &str = r#"{"id":"0b6c1f2e-5d7a-4c1e-9b8a-2f4d6e8a1c3b","type":"#;
    const SEAT: &str = r#""occurredAt":"2026-11-22T08:00:00.123Z","email":"seat@example.com","account":"0190f3a2-7c1e-7b3a-9e44-5c2d1a0b9f80","device":"device-1","session":"s-1","project":"demo""#;

    #[test]
    fn refusals_have_the_contracts_exact_wire_shape() {
        let about = |kind| Report::about(kind, Some("s-1"), Some("demo"));
        let golden = [
            (
                about(EventType::SessionRefused).with_category(Some("cyber")),
                r#""session.refused","#,
                r#","activity":null,"reason":null,"category":"cyber"}"#,
            ),
            (
                about(EventType::SessionRefused),
                r#""session.refused","#,
                r#","activity":null,"reason":null,"category":null}"#,
            ),
            (
                about(EventType::SessionRefusalSuspected).with_category(Some("cyber")),
                r#""session.refusal_suspected","#,
                r#","activity":null,"reason":null}"#,
            ),
            (
                about(EventType::SessionWorking)
                    .with_activity(Activity::Editing)
                    .with_category(Some("cyber")),
                r#""session.working","#,
                r#","activity":"editing","reason":null}"#,
            ),
            (
                about(EventType::SessionIdle),
                r#""session.idle","#,
                r#","activity":null,"reason":null}"#,
            ),
        ];
        for (report, kind, tail) in golden {
            let event = fixed(report);
            let text = serde_json::to_string(&event).unwrap();
            assert_eq!(text, format!("{HEAD}{kind}{SEAT}{tail}"));
            let back: WireEvent = serde_json::from_str(&text).unwrap();
            assert_eq!(back, event, "kept as saved: {text}");
        }
        // An event saved before refusals were reported reads as it was written.
        let saved = format!(r#"{HEAD}"session.idle",{SEAT},"activity":null,"reason":null}}"#);
        let event: WireEvent = serde_json::from_str(&saved).unwrap();
        assert_eq!(event.category, None);
        assert_eq!(serde_json::to_string(&event).unwrap(), saved);
    }

    #[test]
    fn project_names_follow_the_servers_rule() {
        assert_eq!(project_name("my-app").as_deref(), Some("my-app"));
        assert_eq!(project_name("back\\slash").as_deref(), Some("backslash"));
        assert_eq!(project_name("a/b").as_deref(), Some("ab"));
        assert_eq!(
            project_name("\u{202E}gnp.exe\u{200B}").as_deref(),
            Some("gnp.exe"),
            "bidi overrides and zero-width characters go"
        );
        assert_eq!(
            project_name("\u{FEFF} spaced \u{2066}").as_deref(),
            Some("spaced")
        );
        assert_eq!(project_name("bell\u{7}tab\t").as_deref(), Some("belltab"));
        let long = project_name(&"n".repeat(200)).unwrap();
        assert_eq!(long.chars().count(), 128);
        let wide = project_name(&"專".repeat(200)).unwrap();
        assert_eq!(
            wide.chars().count(),
            128,
            "counted in characters, not bytes"
        );
        for nothing in ["", "   ", ".", "..", "\\", "/", "\u{200B}\u{200C}", " . "] {
            assert_eq!(project_name(nothing), None, "{nothing:?}");
        }
        assert_eq!(project_name("...").as_deref(), Some("..."));
        let report = Report::about(EventType::SessionStarted, Some("s"), Some("\u{202E}.."));
        assert_eq!(report.project, None);
    }

    #[test]
    fn a_batch_takes_the_oldest_events_that_fit() {
        let present = vec!["dev@example.com".to_owned()];
        let events: Vec<WireEvent> = (0..500).map(|_| event(EventType::SessionIdle)).collect();
        let batch = batch(&present, &[], &[], &events, &[]);
        assert_eq!(batch.ids.len(), MAX_EVENTS);
        assert_eq!(batch.ids[0], events[0].id);
        assert!(serde_json::to_vec(&batch.body).unwrap().len() <= MAX_BODY);
        assert_eq!(batch.body["present"][0], "dev@example.com");

        let mut large = event(EventType::SessionWorking);
        large.project = Some("p".repeat(128));
        large.email = format!("{}@example.com", "a".repeat(240));
        let many: Vec<WireEvent> = (0..199).map(|_| large.clone()).collect();
        let batch = super::batch(&present, &[], &[], &many, &[]);
        assert!(batch.ids.len() < 199, "the size limit applies first");
        assert!(serde_json::to_vec(&batch.body).unwrap().len() <= MAX_BODY);

        let heartbeat = super::batch(&present, &[], &[], &[], &[]);
        assert!(heartbeat.ids.is_empty());
        assert_eq!(heartbeat.body["events"], serde_json::json!([]));

        let mut crowd: Vec<String> = (0..250).map(|n| format!("seat-{n}@example.com")).collect();
        crowd.insert(0, format!("{}@example.com", "x".repeat(320)));
        let capped = super::batch(&crowd, &[], &[], &[], &[]);
        let listed = capped.body["present"].as_array().unwrap();
        assert_eq!(listed.len(), MAX_PRESENT);
        assert_eq!(listed[0], "seat-0@example.com", "too long for the server");
        assert_eq!(
            serde_json::to_value(&capped.present).unwrap(),
            capped.body["present"],
            "the answer speaks for the seats sent"
        );
    }

    fn reading(session: &str) -> Reading {
        Reading {
            session: session.to_owned(),
            at: Timestamp::from_millisecond(1_794_643_200_123).unwrap(),
            limits: vec![
                Limit {
                    kind: "five_hour".into(),
                    percent_used: number(42.0).unwrap(),
                    resets_at: Some("2026-11-15T10:00:00Z".into()),
                },
                Limit {
                    kind: "seven_day".into(),
                    percent_used: number(7.5).unwrap(),
                    resets_at: None,
                },
            ],
            requests: 1,
            cost_usd: number(0.37),
        }
    }

    fn usage() -> WireUsage {
        let account: InstanceId = "0190f3a2-7c1e-7b3a-9e44-5c2d1a0b9f80".parse().unwrap();
        WireUsage::new(reading("s-1"), "dev@example.com", account, "device-1")
    }

    #[test]
    fn usage_readings_have_the_designed_wire_shape() {
        let usage = usage();
        let value = serde_json::to_value(&usage).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "id": usage.id.to_string(),
                "email": "dev@example.com",
                "account": "0190f3a2-7c1e-7b3a-9e44-5c2d1a0b9f80",
                "device": "device-1",
                "session": "s-1",
                "at": "2026-11-14T08:00:00.123Z",
                "limits": [
                    {"kind": "five_hour", "percentUsed": 42, "resetsAt": "2026-11-15T10:00:00Z"},
                    {"kind": "seven_day", "percentUsed": 7.5, "resetsAt": null},
                ],
                "requests": 1,
                "costUsd": 0.37,
            })
        );
        assert_eq!(
            serde_json::to_string(&value["limits"][0]["percentUsed"]).unwrap(),
            "42",
            "a whole number reads as one"
        );
        let back: WireUsage = serde_json::from_value(value).unwrap();
        assert_eq!(back, usage);
        let unknown = WireUsage {
            cost_usd: None,
            ..usage
        };
        assert_eq!(
            serde_json::to_value(unknown).unwrap()["costUsd"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn a_line_from_cm_becomes_a_reading() {
        let limit = |kind: &str, percent_used: f64, resets_at: Option<&str>| UsageLimit {
            kind: kind.into(),
            percent_used,
            resets_at: resets_at.map(str::to_owned),
        };
        let line = UsageLine {
            session: "s-1".into(),
            at_ms: 1,
            account: cm_instance::SessionAccount::Own,
            limits: vec![
                limit("five_hour", 42.0, Some("2026-11-15T18:00:00+08:00")),
                limit("seven_day", 7.25, Some("2026-11-20T10:00:00.5Z")),
                limit("spend_limit", 150.0, Some("2026-13-45T99:99:99Z")),
                limit("other", 0.0, None),
            ],
            requests: 1,
            cost_usd: Some(0.37),
        };
        let at = Timestamp::from_millisecond(1_794_643_200_123).unwrap();
        let reading = Reading::from_line(&line, at);
        assert_eq!(reading.session, "s-1");
        assert_eq!(reading.at, at, "the time the loop settled on");
        assert_eq!(reading.requests, 1);
        assert_eq!(reading.cost_usd, number(0.37));
        let limits = serde_json::to_value(&reading.limits).unwrap();
        assert_eq!(
            limits,
            serde_json::json!([
                {"kind": "five_hour", "percentUsed": 42, "resetsAt": "2026-11-15T10:00:00Z"},
                {"kind": "seven_day", "percentUsed": 7.25, "resetsAt": "2026-11-20T10:00:00.5Z"},
                {"kind": "spend_limit", "percentUsed": 150, "resetsAt": null},
                {"kind": "other", "percentUsed": 0, "resetsAt": null},
            ]),
            "in UTC; a time that can't be costs only the time"
        );
        let snapshot = UsageLine {
            limits: Vec::new(),
            requests: 0,
            cost_usd: None,
            ..line
        };
        let reading = Reading::from_line(&snapshot, at);
        assert_eq!((reading.requests, reading.cost_usd), (0, None));
        assert!(reading.limits.is_empty());
    }

    #[test]
    fn numbers_are_written_as_simply_as_they_read() {
        let text = |value: f64| number(value).map(|number| number.to_string());
        assert_eq!(text(42.0).as_deref(), Some("42"));
        assert_eq!(text(0.0).as_deref(), Some("0"));
        assert_eq!(text(-3.0).as_deref(), Some("-3"));
        assert_eq!(text(0.37).as_deref(), Some("0.37"));
        assert_eq!(text(1e300).as_deref(), Some("1e+300"));
        assert_eq!(text(f64::NAN), None);
        assert_eq!(text(f64::INFINITY), None);
    }

    #[test]
    fn a_batch_carries_usage_only_when_there_is_some_and_after_the_events() {
        let present = vec!["dev@example.com".to_owned()];
        let events: Vec<WireEvent> = (0..3).map(|_| event(EventType::SessionIdle)).collect();
        let without = batch(&present, &[], &[], &events, &[]);
        assert!(
            without.body.get("usage").is_none(),
            "a server from before usage takes it"
        );
        assert!(without.usage.is_empty());

        // A reading without limits is small enough for the count to be what stops.
        let small: Vec<WireUsage> = (0..500)
            .map(|_| WireUsage {
                limits: Vec::new(),
                ..usage()
            })
            .collect();
        let with = batch(&present, &[], &[], &events, &small);
        assert_eq!(with.ids.len(), 3);
        assert_eq!(with.usage.len(), MAX_USAGE, "at most 200 a request");
        assert_eq!(with.usage[0], small[0].id, "the oldest first");
        assert_eq!(with.body["usage"].as_array().unwrap().len(), MAX_USAGE);
        assert!(serde_json::to_vec(&with.body).unwrap().len() <= MAX_BODY);

        // With their limits, 200 of them don't fit: the size is what stops.
        let readings: Vec<WireUsage> = (0..500).map(|_| usage()).collect();
        let sized = batch(&present, &[], &[], &events, &readings);
        assert!(
            (1..MAX_USAGE).contains(&sized.usage.len()),
            "{}",
            sized.usage.len()
        );
        let size = serde_json::to_vec(&sized.body).unwrap().len();
        assert!(size <= MAX_BODY, "{size}");
        let next = serde_json::to_vec(&readings[sized.usage.len()])
            .unwrap()
            .len();
        assert!(size + next + 1 > MAX_BODY, "as many as fit: {size}");

        // Events fill the body first; readings take the room left.
        let full: Vec<WireEvent> = (0..MAX_EVENTS)
            .map(|_| event(EventType::SessionWorking))
            .collect();
        let crowded = batch(&present, &[], &[], &full, &readings);
        assert_eq!(crowded.ids.len(), MAX_EVENTS);
        assert!(
            (1..MAX_USAGE).contains(&crowded.usage.len()),
            "{}",
            crowded.usage.len()
        );
        let size = serde_json::to_vec(&crowded.body).unwrap().len();
        assert!(size <= MAX_BODY, "{size}");
        let ids: Vec<&str> = crowded.body["usage"]
            .as_array()
            .map(|usage| {
                usage
                    .iter()
                    .map(|item| item["id"].as_str().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        let expected: Vec<String> = crowded.usage.iter().map(Uuid::to_string).collect();
        assert_eq!(ids, expected, "the ids are the ones sent");

        let only_usage = batch(&present, &[], &[], &[], &readings[..2]);
        assert_eq!(only_usage.body["events"], serde_json::json!([]));
        assert_eq!(only_usage.usage.len(), 2);
    }

    fn plan(email: &str) -> WirePlan {
        WirePlan {
            email: email.to_owned(),
            name: Some("Team".into()),
            seat_tier: Some("team_premium".into()),
            billing_type: None,
            rate_tier: None,
        }
    }

    #[test]
    fn a_batch_carries_plans_only_for_the_seats_it_lists() {
        let present = vec!["dev@example.com".to_owned(), "seat@example.com".to_owned()];
        let without = batch(&present, &[], &[], &[], &[]);
        assert!(
            without.body.get("plans").is_none(),
            "most requests have none"
        );
        assert!(without.plans.is_empty());

        let plans = [plan("seat@example.com"), plan("gone@example.com")];
        let with = batch(&present, &plans, &[], &[], &[]);
        assert_eq!(
            with.body["plans"],
            serde_json::json!([
                {"email": "seat@example.com", "name": "Team", "seatTier": "team_premium"},
            ]),
            "a seat not in present would be skipped by the server"
        );
        assert_eq!(with.plans, [plan("seat@example.com")]);
        assert_eq!(with.body["events"], serde_json::json!([]));

        // Never more entries than `present`, which would cost the whole request.
        let many: Vec<WirePlan> = (0..250)
            .map(|n| plan(&format!("seat-{n}@example.com")))
            .collect();
        let crowd: Vec<String> = many.iter().map(|plan| plan.email.clone()).collect();
        let capped = batch(&crowd, &many, &[], &[], &[]);
        let listed = capped.body["present"].as_array().unwrap().len();
        let entries = capped.body["plans"].as_array().unwrap().len();
        assert_eq!(listed, MAX_PRESENT);
        assert!((1..=listed).contains(&entries), "{entries}");
        assert!(serde_json::to_vec(&capped.body).unwrap().len() <= MAX_BODY);

        // With events, the body still fits and the plans go first.
        let events: Vec<WireEvent> = (0..MAX_EVENTS)
            .map(|_| event(EventType::SessionWorking))
            .collect();
        let full = batch(&present, &plans, &[], &events, &[]);
        assert_eq!(full.plans.len(), 1);
        assert!(serde_json::to_vec(&full.body).unwrap().len() <= MAX_BODY);
    }

    fn version(email: &str) -> WireVersion {
        WireVersion {
            email: email.to_owned(),
            version: "2.1.327".into(),
        }
    }

    #[test]
    fn a_batch_carries_versions_only_for_the_seats_it_lists() {
        let present = vec!["dev@example.com".to_owned(), "seat@example.com".to_owned()];
        let without = batch(&present, &[], &[], &[], &[]);
        assert!(
            without.body.get("claude").is_none(),
            "most requests have none"
        );
        assert!(without.claude.is_empty());

        let versions = [version("seat@example.com"), version("gone@example.com")];
        let with = batch(&present, &[plan("seat@example.com")], &versions, &[], &[]);
        assert_eq!(
            with.body["claude"],
            serde_json::json!([{"email": "seat@example.com", "version": "2.1.327"}]),
            "only seats in present, each exactly its address and version"
        );
        assert_eq!(with.claude, [version("seat@example.com")]);
        assert_eq!(with.plans.len(), 1, "beside the plans");

        // Never more entries than `present`, which would cost the whole request.
        let many: Vec<WireVersion> = (0..250)
            .map(|n| version(&format!("seat-{n}@example.com")))
            .collect();
        let crowd: Vec<String> = many.iter().map(|entry| entry.email.clone()).collect();
        let capped = batch(&crowd, &[], &many, &[], &[]);
        let listed = capped.body["present"].as_array().unwrap().len();
        let entries = capped.body["claude"].as_array().unwrap().len();
        assert_eq!(listed, MAX_PRESENT);
        assert!((1..=listed).contains(&entries), "{entries}");
        assert_eq!(capped.claude.len(), entries);
        assert!(serde_json::to_vec(&capped.body).unwrap().len() <= MAX_BODY);

        let events: Vec<WireEvent> = (0..MAX_EVENTS)
            .map(|_| event(EventType::SessionWorking))
            .collect();
        let full = batch(&present, &[], &versions, &events, &[]);
        assert_eq!(full.claude.len(), 1);
        assert!(serde_json::to_vec(&full.body).unwrap().len() <= MAX_BODY);
    }
}
