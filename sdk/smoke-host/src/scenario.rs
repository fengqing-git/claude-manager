//! What a scenario (`smoke.json` beside a plugin's manifest) scripts: what the pretend app answers,
//! the events it sends, and, for each run, when to stop the plugin and what it must have done.
//!
//! ```json
//! {
//!   "startAt": "2026-12-12T08:00:00Z",
//!   "methods": {
//!     "accounts.list": [{"answers": [{"ok": [{"instance": {"id": "a1", "name": "Work"}}]}]}],
//!     "accounts.quota": [{"params": {"instance": "a1"}, "answers": [{"ok": {}}, {"error": {"code": "unavailable"}}]}]
//!   },
//!   "events": [{"name": "accounts.status", "account": "a1", "payload": {"instance": "a1"}}],
//!   "runs": [{
//!     "name": "first run", "language": "en", "storage": {}, "methods": {},
//!     "stopAfterMs": 3600000, "stopWhen": {"notifications": 2, "idle": true},
//!     "pageMessages": [["page", {"kind": "hello"}]],
//!     "expect": {"notifications": [["title", "body"]], "logs": ["text"], "storage": {"key": null}, "posts": [["page", {}]]}
//!   }]
//! }
//! ```
//!
//! An answer's `ok` gives only the fields that matter; the rest of the value is filled in with the
//! least that fits its type. The n-th call that matches `params` gets the n-th answer, and the
//! last answer again after that.
//!
//! A run stops the plugin when its sleep would pass `stopAfterMs`, when it has sent
//! `stopWhen.notifications`, or, with `stopWhen.idle`, once it has called nothing for a moment.
//! Each of `pageMessages` goes to `ui-messages.on-message` once the plugin is idle.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use wasmtime::error::Context as _;
use wasmtime::{Result, bail, ensure};

use crate::convert::Api;

pub struct Scenario {
    pub plugin: String,
    pub version: String,
    pub kind: String,
    pub permissions: Vec<String>,
    pub pages: Vec<String>,
    /// The hosts `http.fetch` may reach, as `network.domains` names them, lowercased.
    pub domains: Vec<String>,
    pub start_ms: u64,
    pub methods: Map<String, Value>,
    pub events: Vec<Event>,
    pub runs: Vec<Run>,
}

pub struct Event {
    pub name: String,
    pub account: Option<String>,
    /// The app's JSON text of what it carries.
    pub json: String,
}

pub struct Run {
    pub name: String,
    pub language: String,
    /// Answers of this run alone, in place of the scenario's for the same methods.
    pub methods: Map<String, Value>,
    pub storage: BTreeMap<String, String>,
    pub stop_after_ms: Option<u64>,
    pub stop_after_notifications: Option<usize>,
    pub stop_when_idle: bool,
    pub page_messages: Vec<(String, Value)>,
    pub expect: Expect,
}

#[derive(Default)]
pub struct Expect {
    pub notifications: Option<Vec<(String, String)>>,
    pub logs: Vec<String>,
    pub storage: BTreeMap<String, Option<String>>,
    pub posts: Vec<(String, Value)>,
    pub errors_allowed: bool,
}

impl Scenario {
    pub fn read(api: &Api, manifest: &Value, scenario: &Value) -> Result<Self> {
        let text = |value: &Value, what: &str| {
            value
                .as_str()
                .map(str::to_owned)
                .with_context(|| format!("{what} is not text"))
        };
        let mut permissions: Vec<String> = manifest["permissions"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| text(&item["scope"], "a permission's scope"))
                    .collect::<Result<_>>()
            })
            .transpose()?
            .unwrap_or_default();
        // Every plugin may keep things, even when its manifest doesn't ask.
        if !permissions.iter().any(|scope| scope == "storage") {
            permissions.push("storage".into());
        }
        let pages = manifest["ui"]["placements"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| text(&item["id"], "a placement's id"))
                    .collect::<Result<_>>()
            })
            .transpose()?
            .unwrap_or_default();
        let domains = manifest["network"]["domains"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|item| {
                        text(&item["host"], "a domain's host").map(|host| host.to_ascii_lowercase())
                    })
                    .collect::<Result<_>>()
            })
            .transpose()?
            .unwrap_or_default();
        let start_at = text(&scenario["startAt"], "startAt")?;
        let start_ms = parse_timestamp(&start_at)
            .with_context(|| format!("startAt {start_at} is no RFC 3339 time"))?;
        let events = scenario["events"]
            .as_array()
            .map(|events| {
                events
                    .iter()
                    .map(|event| read_event(api, event))
                    .collect::<Result<_>>()
            })
            .transpose()?
            .unwrap_or_default();
        let runs = scenario["runs"].as_array().context("a scenario has runs")?;
        ensure!(!runs.is_empty(), "a scenario has runs");
        Ok(Self {
            plugin: text(&manifest["slug"], "slug")?,
            version: text(&manifest["version"], "version")?,
            kind: text(&manifest["kind"], "kind")?,
            permissions,
            pages,
            domains,
            start_ms,
            methods: scenario["methods"].as_object().cloned().unwrap_or_default(),
            events,
            runs: runs.iter().map(read_run).collect::<Result<_>>()?,
        })
    }

    /// The config the app gives `lifecycle.start`.
    pub fn config(&self, run: &Run) -> String {
        serde_json::json!({
            "plugin": self.plugin,
            "version": self.version,
            "kind": self.kind,
            "accounts": [],
            "permissions": self.permissions,
            "language": run.language,
        })
        .to_string()
    }
}

fn read_event(api: &Api, event: &Value) -> Result<Event> {
    let name = event["name"].as_str().context("an event has a name")?;
    let known = api
        .event(name)
        .with_context(|| format!("api.json has no event {name}"))?;
    let json = match &known["payload"] {
        Value::Null => Value::Null,
        ty => api
            .fill(ty, event.get("payload"))
            .with_context(|| format!("event {name}"))?,
    };
    Ok(Event {
        name: name.to_owned(),
        account: event["account"].as_str().map(str::to_owned),
        json: json.to_string(),
    })
}

fn read_run(run: &Value) -> Result<Run> {
    let name = run["name"].as_str().context("a run has a name")?.to_owned();
    let pairs = |value: &Value, what: &str| -> Result<Vec<(String, Value)>> {
        let Some(items) = value.as_array() else {
            return Ok(Vec::new());
        };
        items
            .iter()
            .map(|item| match item.as_array().map(Vec::as_slice) {
                Some([Value::String(first), second]) => Ok((first.clone(), second.clone())),
                _ => bail!("run {name}: {what} are [text, value] pairs"),
            })
            .collect()
    };
    let expect = &run["expect"];
    let notifications = match &expect["notifications"] {
        Value::Null => None,
        list => Some(
            pairs(list, "notifications")?
                .into_iter()
                .map(|(title, body)| {
                    Ok((
                        title,
                        body.as_str()
                            .context("a notification's body is text")?
                            .to_owned(),
                    ))
                })
                .collect::<Result<_>>()?,
        ),
    };
    let storage_of = |value: &Value| -> Result<BTreeMap<String, Option<String>>> {
        let Some(object) = value.as_object() else {
            return Ok(BTreeMap::new());
        };
        object
            .iter()
            .map(|(key, value)| match value {
                Value::Null => Ok((key.clone(), None)),
                Value::String(text) => Ok((key.clone(), Some(text.clone()))),
                _ => bail!("run {name}: storage values are text or null"),
            })
            .collect()
    };
    Ok(Run {
        language: run["language"].as_str().unwrap_or("en").to_owned(),
        methods: run["methods"].as_object().cloned().unwrap_or_default(),
        storage: storage_of(&run["storage"])?
            .into_iter()
            .filter_map(|(key, value)| Some((key, value?)))
            .collect(),
        stop_after_ms: run["stopAfterMs"].as_u64(),
        stop_after_notifications: run["stopWhen"]["notifications"]
            .as_u64()
            .map(|n| n as usize),
        stop_when_idle: run["stopWhen"]["idle"].as_bool().unwrap_or(false),
        page_messages: pairs(&run["pageMessages"], "page messages")?,
        expect: Expect {
            notifications,
            logs: expect["logs"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            storage: storage_of(&expect["storage"])?,
            posts: pairs(&expect["posts"], "posts")?,
            errors_allowed: expect["errorsAllowed"].as_bool().unwrap_or(false),
        },
        name,
    })
}

/// `2026-12-12T08:00:00Z` in milliseconds since 1970.
pub fn parse_timestamp(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let mut time = time.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100
        + day_of_year
        - 719_468;
    u64::try_from((days * 86_400 + hour * 3_600 + minute * 60 + second) * 1_000).ok()
}
