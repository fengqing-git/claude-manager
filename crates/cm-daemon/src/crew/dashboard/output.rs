//! What the person's dashboard command prints, read as untrusted: only a JSON object with a
//! `metrics` list (all of the output, or its last line that is one) is looked at, every metric is
//! checked and bounded, and what is wrong is told plainly instead of guessed at.

use std::collections::HashSet;
use std::time::Duration;

use cm_proto::{
    CrewDashboardProblem, CrewDashboardProblemKind, CrewDashboardStatus, CrewMetricBetter,
    CrewMetricFault, MAX_CREW_DASHBOARD_PROBLEMS, MAX_CREW_METRIC_KEY_CHARS,
    MAX_CREW_METRIC_LABEL_CHARS, MAX_CREW_METRIC_UNIT_CHARS, MAX_CREW_METRICS,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::crew::machines::{last_said, shell};
use crate::team::Computer;

/// How long the command may take.
const TIMEOUT: Duration = Duration::from_secs(60);
pub(super) const MAX_DETAIL_CHARS: usize = 300;

/// One metric of a reading, checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Metric {
    pub(super) key: String,
    pub(super) label: String,
    pub(super) value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) unit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) better: Option<CrewMetricBetter>,
}

/// What one run printed that could be read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Reading {
    pub(super) metrics: Vec<Metric>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) status: Option<CrewDashboardStatus>,
}

/// How one run went: a reading when it printed one, and what was wrong.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Read {
    pub(super) reading: Option<Reading>,
    pub(super) problems: Vec<CrewDashboardProblem>,
}

impl Read {
    fn failed(problem: CrewDashboardProblem) -> Self {
        Self {
            reading: None,
            problems: vec![problem],
        }
    }
}

/// Runs `command` as the machine status command runs, with the person's login shell in
/// `folder`, and reads what it printed.
pub(super) async fn run(computer: &Computer, command: &str, folder: Option<&str>) -> Read {
    let (program, args) = shell(command, folder);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let began = tokio::time::Instant::now();
    match computer.check(&program, &args, TIMEOUT).await {
        Ok(ran) if ran.code == Some(0) => parse(&ran.stdout),
        Ok(ran) => Read::failed(CrewDashboardProblem {
            code: ran.code,
            detail: last_said(&ran.stderr).map(|line| shown(line, MAX_DETAIL_CHARS)),
            ..problem(CrewDashboardProblemKind::Exited)
        }),
        Err(_) if began.elapsed() >= TIMEOUT => {
            Read::failed(problem(CrewDashboardProblemKind::TimedOut))
        }
        Err(why) => Read::failed(CrewDashboardProblem {
            detail: Some(shown(&why, MAX_DETAIL_CHARS)).filter(|why| !why.is_empty()),
            ..problem(CrewDashboardProblemKind::NotRun)
        }),
    }
}

/// `{"metrics":[{"key","label","value","unit"?,"better"?}],"status"?}`.
pub(super) fn parse(stdout: &str) -> Read {
    let Some((object, list)) = answer(stdout) else {
        return Read::failed(problem(CrewDashboardProblemKind::NotJson));
    };
    let mut problems = Vec::new();
    let mut kept: Vec<Metric> = Vec::new();
    let mut keys = HashSet::new();
    let mut is_full = false;
    for (at, entry) in list.iter().enumerate() {
        let metric = match metric(entry) {
            Ok(metric) => metric,
            Err(why) => {
                problems.push(fault(at, why));
                continue;
            }
        };
        if !keys.insert(metric.key.clone()) {
            problems.push(fault(at, CrewMetricFault::Repeated));
        } else if kept.len() < MAX_CREW_METRICS {
            kept.push(metric);
        } else {
            is_full = true;
        }
    }
    let status = match object.get("status") {
        None | Some(Value::Null) => None,
        Some(Value::String(word)) if word == "green" => Some(CrewDashboardStatus::Green),
        Some(Value::String(word)) if word == "red" => Some(CrewDashboardStatus::Red),
        Some(_) => {
            problems.insert(0, problem(CrewDashboardProblemKind::Status));
            None
        }
    };
    // What is wrong with the whole comes first.
    if is_full {
        problems.insert(
            0,
            CrewDashboardProblem {
                count: u32::try_from(list.len()).ok(),
                ..problem(CrewDashboardProblemKind::TooMany)
            },
        );
    }
    problems.truncate(MAX_CREW_DASHBOARD_PROBLEMS);
    Read {
        reading: Some(Reading {
            metrics: kept,
            status,
        }),
        problems,
    }
}

/// The JSON object with a `metrics` list: all of the output, or its last line that is one.
fn answer(stdout: &str) -> Option<(Map<String, Value>, Vec<Value>)> {
    let object = |text: &str| {
        let text = text.trim();
        if !text.starts_with('{') {
            return None;
        }
        match serde_json::from_str::<Value>(text).ok()? {
            Value::Object(mut object) => match object.remove("metrics")? {
                Value::Array(list) => Some((object, list)),
                _ => None,
            },
            _ => None,
        }
    };
    object(stdout).or_else(|| stdout.lines().rev().find_map(object))
}

fn metric(entry: &Value) -> Result<Metric, CrewMetricFault> {
    let Value::Object(entry) = entry else {
        return Err(CrewMetricFault::NotObject);
    };
    let key = entry
        .get("key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|key| is_key(key))
        .ok_or(CrewMetricFault::Key)?;
    let value = entry
        .get("value")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or(CrewMetricFault::Value)?;
    let better = match entry.get("better") {
        None | Some(Value::Null) => None,
        Some(Value::String(word)) if word == "up" => Some(CrewMetricBetter::Up),
        Some(Value::String(word)) if word == "down" => Some(CrewMetricBetter::Down),
        Some(_) => return Err(CrewMetricFault::Better),
    };
    let text = |name: &str, max: usize| {
        entry
            .get(name)
            .and_then(Value::as_str)
            .map(|text| shown(text, max))
            .filter(|text| !text.is_empty())
    };
    Ok(Metric {
        key: key.to_owned(),
        label: text("label", MAX_CREW_METRIC_LABEL_CHARS).unwrap_or_else(|| key.to_owned()),
        value,
        unit: text("unit", MAX_CREW_METRIC_UNIT_CHARS),
        better,
    })
}

/// What keeps a metric's trend from one run to the next: letters, digits, `_`, `-`, `.`, `:`.
pub(super) fn is_key(key: &str) -> bool {
    (1..=MAX_CREW_METRIC_KEY_CHARS).contains(&key.chars().count())
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

/// One line of the command's words as it may be shown: no control characters, and none of the
/// invisible separators and direction marks that make text read otherwise than it is.
pub(super) fn shown(text: &str, max: usize) -> String {
    let visible: String = text.chars().filter(|c| !is_hidden(*c)).collect();
    crate::team::stream::clean(&visible, max)
}

fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
    )
}

fn problem(kind: CrewDashboardProblemKind) -> CrewDashboardProblem {
    CrewDashboardProblem {
        kind,
        code: None,
        metric: None,
        fault: None,
        count: None,
        detail: None,
    }
}

fn fault(at: usize, why: CrewMetricFault) -> CrewDashboardProblem {
    CrewDashboardProblem {
        metric: u32::try_from(at + 1).ok(),
        fault: Some(why),
        ..problem(CrewDashboardProblemKind::Metric)
    }
}
