//! What is kept of a project's dashboard between runs and restarts, in
//! `<data>/crew-dashboards/<project>.json` (0700 and 0600): the latest reading that worked, how
//! the last run went, and one value per metric a day for the last 30 days. Only checked project
//! ids name files; what a file holds is bounded again as it is read.

use std::collections::{BTreeMap, HashSet};
use std::io::{self, Read as _};
use std::path::Path;

use cm_proto::{
    CREW_METRIC_DAYS, CrewDashboard, CrewDashboardProblem, CrewMetric, CrewMetricDay,
    MAX_CREW_DASHBOARD_PROBLEMS, MAX_CREW_METRIC_LABEL_CHARS, MAX_CREW_METRIC_UNIT_CHARS,
    MAX_CREW_METRICS, is_crew_project_id,
};
use jiff::civil::Date;
use jiff::{Span, Timestamp};
use serde::{Deserialize, Serialize};

use super::output::{MAX_DETAIL_CHARS, Metric, Read, Reading, is_key, shown};

/// Most metrics one day keeps: those of the day's latest reading first.
const MAX_DAY_VALUES: usize = 2 * MAX_CREW_METRICS;
/// The most of a file read back; what is kept is far less.
const MAX_FILE_BYTES: u64 = 256 * 1024;
const EXTENSION: &str = ".json";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Kept {
    #[serde(skip_serializing_if = "Option::is_none")]
    reading: Option<Reading>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    checked_at: Option<Timestamp>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    problems: Vec<CrewDashboardProblem>,
    /// Each day's last value of each metric, on this computer's clock.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    days: BTreeMap<Date, BTreeMap<String, f64>>,
}

impl Kept {
    /// How a run that ended `at` went; it is `today` on this computer's clock.
    pub(super) fn record(&mut self, read: Read, at: Timestamp, today: Date) {
        self.checked_at = Some(at);
        self.problems = read.problems;
        if let Some(reading) = read.reading {
            let day = self.days.entry(today).or_default();
            let mut values: BTreeMap<String, f64> = reading
                .metrics
                .iter()
                .map(|metric| (metric.key.clone(), metric.value))
                .collect();
            // The day's earlier metrics stay, as many as there is room for.
            for (key, value) in std::mem::take(day) {
                if values.len() >= MAX_DAY_VALUES {
                    break;
                }
                values.entry(key).or_insert(value);
            }
            *day = values;
            self.reading = Some(reading);
            self.read_at = Some(at);
        }
        let first = first_day(today);
        self.days.retain(|day, _| *day >= first);
    }

    /// When the command last ended.
    pub(super) fn checked_at(&self) -> Option<Timestamp> {
        self.checked_at
    }

    /// The latest reading that worked, and when it was made.
    pub(super) fn latest(&self) -> Option<(&Reading, Timestamp)> {
        Some((self.reading.as_ref()?, self.read_at?))
    }

    /// What went wrong the last time.
    pub(super) fn problems(&self) -> &[CrewDashboardProblem] {
        &self.problems
    }

    /// The metric's value on the latest day before `day` that has one.
    pub(super) fn before(&self, key: &str, day: Date) -> Option<CrewMetricDay> {
        self.days.range(..day).rev().find_map(|(day, values)| {
            values.get(key).map(|value| CrewMetricDay {
                day: *day,
                value: *value,
            })
        })
    }

    pub(super) fn view(
        &self,
        project: &str,
        has_command: bool,
        is_checking: bool,
        today: Date,
    ) -> CrewDashboard {
        let first = first_day(today);
        let trend = |metric: &Metric| -> Vec<CrewMetricDay> {
            self.days
                .range(first..)
                .filter_map(|(day, values)| {
                    values.get(&metric.key).map(|value| CrewMetricDay {
                        day: *day,
                        value: *value,
                    })
                })
                .collect()
        };
        let reading = self.reading.as_ref();
        CrewDashboard {
            project: project.to_owned(),
            has_command,
            metrics: reading
                .map(|reading| {
                    reading
                        .metrics
                        .iter()
                        .map(|metric| CrewMetric {
                            key: metric.key.clone(),
                            label: metric.label.clone(),
                            value: metric.value,
                            unit: metric.unit.clone(),
                            better: metric.better,
                            days: trend(metric),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            status: reading.and_then(|reading| reading.status),
            read_at: self.read_at,
            checked_at: self.checked_at,
            problems: self.problems.clone(),
            is_checking,
        }
    }

    /// What a file held, bounded as if it came from the command itself.
    fn checked(mut self) -> Self {
        if let Some(reading) = &mut self.reading {
            let mut keys = HashSet::new();
            reading.metrics.retain(|metric| {
                is_key(&metric.key) && metric.value.is_finite() && keys.insert(metric.key.clone())
            });
            reading.metrics.truncate(MAX_CREW_METRICS);
            for metric in &mut reading.metrics {
                metric.label = shown(&metric.label, MAX_CREW_METRIC_LABEL_CHARS);
                if metric.label.is_empty() {
                    metric.label.clone_from(&metric.key);
                }
                metric.unit = metric
                    .unit
                    .as_deref()
                    .map(|unit| shown(unit, MAX_CREW_METRIC_UNIT_CHARS))
                    .filter(|unit| !unit.is_empty());
            }
        }
        self.problems.truncate(MAX_CREW_DASHBOARD_PROBLEMS);
        for problem in &mut self.problems {
            problem.detail = problem
                .detail
                .as_deref()
                .map(|detail| shown(detail, MAX_DETAIL_CHARS));
        }
        for values in self.days.values_mut() {
            values.retain(|key, value| is_key(key) && value.is_finite());
            while values.len() > MAX_DAY_VALUES {
                values.pop_last();
            }
        }
        while self.days.len() > CREW_METRIC_DAYS {
            self.days.pop_first();
        }
        self
    }
}

/// The first day a trend that ends `today` shows.
fn first_day(today: Date) -> Date {
    let back = i64::try_from(CREW_METRIC_DAYS - 1).unwrap_or(0);
    today.saturating_sub(Span::new().days(back))
}

fn name(project: &str) -> Option<String> {
    is_crew_project_id(project).then(|| format!("{project}{EXTENSION}"))
}

/// What is kept for `project`: nothing when no file is, or it cannot be read. Blocking.
pub(super) fn read(folder: &Path, project: &str) -> Kept {
    let Some(path) = name(project).map(|name| folder.join(name)) else {
        return Kept::default();
    };
    let file = match cm_platform::open_without_links(&path) {
        Ok(file) => file,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(project, error = ?error.kind(), "could not read a project's dashboard; it starts anew");
            }
            return Kept::default();
        }
    };
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_FILE_BYTES).read_to_end(&mut bytes) {
        tracing::warn!(project, error = ?error.kind(), "could not read a project's dashboard; it starts anew");
        return Kept::default();
    }
    match serde_json::from_slice::<Kept>(&bytes) {
        Ok(kept) => kept.checked(),
        Err(_) => {
            tracing::warn!(
                project,
                "a project's dashboard could not be understood; it starts anew"
            );
            Kept::default()
        }
    }
}

/// Blocking.
pub(super) fn save(folder: &Path, project: &str, kept: &Kept) -> io::Result<()> {
    let name =
        name(project).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no project"))?;
    cm_platform::create_private_dir(folder).map_err(io::Error::other)?;
    let bytes = serde_json::to_vec(kept).map_err(io::Error::other)?;
    crate::chat_host::files::replace_file(folder, &name, &bytes)
}

/// Blocking.
pub(super) fn remove(folder: &Path, project: &str) {
    let Some(path) = name(project).map(|name| folder.join(name)) else {
        return;
    };
    if let Err(error) = std::fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(project, error = ?error.kind(), "could not remove a project's dashboard");
    }
}

/// The projects something is kept for. Blocking.
pub(super) fn projects(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let project = name.strip_suffix(EXTENSION)?;
            is_crew_project_id(project).then(|| project.to_owned())
        })
        .collect()
}

#[cfg(test)]
pub(super) fn path(folder: &Path, project: &str) -> std::path::PathBuf {
    folder.join(name(project).unwrap_or_default())
}
