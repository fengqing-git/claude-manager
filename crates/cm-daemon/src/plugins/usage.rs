//! What developer mode reads of a plugin (`plugin.devLogs`, `plugin.devUsage`): its log, and
//! what it did and costs: its calls by method and how the gate refused them, the events it was
//! sent, its restarts, the invokes it let time out, and its process's processor and memory.
//! Both are kept per plugin id from its first start after the daemon started until it is
//! forgotten, across restarts and versions; only names, counts and times, never what a call or
//! an event carried.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cm_platform::{ProcessIdentity, ProcessUsage};
use cm_plugin_channel::{ApiError, ErrorCode};
use cm_proto::{
    DevLogs, MAX_DEV_LOG_LINES, MAX_PLUGIN_USAGE_EVENTS, PluginDenial, PluginEventSeen,
    PluginMethodUsage, PluginResources, PluginRestart, PluginUsage,
};
use jiff::Timestamp;
use tokio::time::Instant;

use super::gate::MAX_EVENT_NAMES;
use super::log::Log;
use super::process::Limits;
use super::{Plugins, lock};

/// Most names counted for one plugin: made-up names past them are not.
const MAX_NAMES: usize = 256;
/// Bytes of a name kept; the rest is cut.
const MAX_NAME_BYTES: usize = 128;
/// Readings closer than this repeat the share before rather than divide by almost no time.
const MIN_SPAN: Duration = Duration::from_millis(200);

/// What the daemon keeps of a plugin from its first start until it is forgotten.
#[derive(Clone, Default)]
pub(super) struct Kept {
    pub(super) log: Arc<Log>,
    pub(super) usage: Arc<Usage>,
}

impl Plugins {
    /// The plugin's log lines with `seq` after `after` (the newest up to [`MAX_DEV_LOG_LINES`]
    /// when `None`); `None` when `id` has not started since the daemon started, or was
    /// forgotten.
    pub(crate) fn dev_logs(&self, id: &str, after: Option<u64>) -> Option<DevLogs> {
        self.kept(id)
            .map(|kept| kept.log.since(after, MAX_DEV_LOG_LINES))
    }

    /// What it called, what was refused, what it costs, the events it got; same `None` rule.
    pub(crate) fn usage(&self, id: &str) -> Option<PluginUsage> {
        let kept = self.kept(id)?;
        let (running_since, process) = self
            .entry(id)
            .map(|entry| entry.running())
            .unwrap_or_default();
        Some(
            kept.usage
                .report(id, running_since, process.as_ref(), self.meter.as_ref()),
        )
    }

    /// Drops the kept log and usage of `id` (the plugin was removed). A program of it that
    /// still runs goes on writing to what it had, which nobody reads: stop it first.
    pub(crate) fn forget(&self, id: &str) {
        lock(&self.kept).remove(id);
    }

    /// What is kept of `id`, from now on if nothing was.
    pub(super) fn keep(&self, id: &str) -> Kept {
        lock(&self.kept).entry(id.to_owned()).or_default().clone()
    }

    pub(super) fn kept(&self, id: &str) -> Option<Kept> {
        lock(&self.kept).get(id).cloned()
    }
}

/// Reads what a process costs now; tests pretend.
pub(crate) trait Meter: Send + Sync {
    /// `None` once the process ended, or when its pid is another program's.
    fn read(&self, process: &ProcessIdentity) -> Option<ProcessUsage>;
}

/// The system's own figures: on Windows those of the outer `cm-plugin-host`, which starts the
/// sandboxed one as a child of its own.
pub(crate) struct SystemMeter;

impl Meter for SystemMeter {
    fn read(&self, process: &ProcessIdentity) -> Option<ProcessUsage> {
        cm_platform::process_usage(process).unwrap_or_else(|error| {
            tracing::debug!(%error, pid = process.pid, "a plugin's process could not be read");
            None
        })
    }
}

/// One plugin's counts.
pub(crate) struct Usage {
    since: Timestamp,
    counts: Mutex<Counts>,
}

#[derive(Default)]
struct Counts {
    methods: HashMap<String, Method>,
    /// Newest first.
    events: VecDeque<Seen>,
    limits: Limits,
    restarts: u32,
    last_restart: Option<PluginRestart>,
    timeouts: u64,
    /// The reading the next processor share is measured from.
    base: Option<Base>,
}

#[derive(Default)]
struct Method {
    calls: u64,
    denied: Vec<Denial>,
    rate_limited: u64,
}

struct Denial {
    code: ErrorCode,
    reason: Option<String>,
    count: u64,
}

struct Seen {
    kind: String,
    at: Timestamp,
}

struct Base {
    process: ProcessIdentity,
    at: Instant,
    cpu_time: Duration,
    /// The share up to this reading, for those too close after it.
    percent: Option<f64>,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            since: Timestamp::now(),
            counts: Mutex::new(Counts {
                events: VecDeque::with_capacity(MAX_PLUGIN_USAGE_EVENTS),
                ..Counts::default()
            }),
        }
    }
}

impl Usage {
    fn counts(&self) -> MutexGuard<'_, Counts> {
        lock(&self.counts)
    }

    /// What the plugin host holds the plugin to, as it starts.
    pub(crate) fn set_limits(&self, limits: Limits) {
        self.counts().limits = limits;
    }

    /// One call of `api`, whatever its answer.
    pub(crate) fn called(&self, api: &str) {
        if let Some(method) = self.counts().method(api) {
            method.calls += 1;
        }
    }

    /// One subscription: a call of each event it lists, as far as one may list.
    pub(crate) fn subscribed(&self, names: &[String]) {
        let listed = &names[..names.len().min(MAX_EVENT_NAMES)];
        let mut counts = self.counts();
        for (index, name) in listed.iter().enumerate() {
            if listed[..index].contains(name) {
                continue;
            }
            if let Some(method) = counts.method(name) {
                method.calls += 1;
            }
        }
    }

    /// `error` answered a call of `api` (or a subscription, at the event `api`) before the
    /// daemon's method ran: counted when the gate or a check refused it, not when it was
    /// merely wrong.
    pub(crate) fn refused(&self, api: &str, error: &ApiError) {
        // The daemon's own errors carry its code in `appCode`; the gate's and the checks' none.
        if error.app_code.is_some()
            || !matches!(
                error.code,
                ErrorCode::Denied | ErrorCode::Unavailable | ErrorCode::RateLimited
            )
        {
            return;
        }
        let mut counts = self.counts();
        let Some(method) = counts.method(api) else {
            return;
        };
        if error.code == ErrorCode::RateLimited {
            method.rate_limited += 1;
            return;
        }
        let reason = error.params.get("reason").map(String::as_str);
        let same =
            |denial: &&mut Denial| denial.code == error.code && denial.reason.as_deref() == reason;
        match method.denied.iter_mut().find(same) {
            Some(denial) => denial.count += 1,
            None => method.denied.push(Denial {
                code: error.code,
                reason: reason.map(str::to_owned),
                count: 1,
            }),
        }
    }

    /// An event went out to the plugin.
    pub(crate) fn sent_event(&self, kind: &str) {
        let at = Timestamp::now();
        let mut counts = self.counts();
        // The oldest makes room, and its name's memory holds the new one.
        let oldest = if counts.events.len() >= MAX_PLUGIN_USAGE_EVENTS {
            counts.events.pop_back()
        } else {
            None
        };
        let mut name = oldest.map(|seen| seen.kind).unwrap_or_default();
        name.clear();
        name.push_str(cut(kind));
        counts.events.push_front(Seen { kind: name, at });
    }

    /// An invoke of the daemon's was not answered in time.
    pub(crate) fn timed_out(&self) {
        let mut counts = self.counts();
        counts.timeouts = counts.timeouts.saturating_add(1);
    }

    /// The plugin's program starts again after it stopped by itself, for `reason`.
    pub(crate) fn restarted(&self, reason: &str) {
        let mut counts = self.counts();
        counts.restarts = counts.restarts.saturating_add(1);
        counts.last_restart = Some(PluginRestart {
            at: Timestamp::now(),
            reason: reason.to_owned(),
        });
    }

    /// The usage of `plugin` now; `process` is its program's while that runs.
    fn report(
        &self,
        plugin: &str,
        running_since: Option<Timestamp>,
        process: Option<&ProcessIdentity>,
        meter: &dyn Meter,
    ) -> PluginUsage {
        // Read before the lock is taken: it asks the system.
        let reading = process.and_then(|process| Some((process, meter.read(process)?)));
        let now = Instant::now();
        let mut counts = self.counts();
        let cpu_percent = counts.share(reading, now);
        PluginUsage {
            plugin: plugin.to_owned(),
            since: self.since,
            methods: counts.methods(),
            resources: PluginResources {
                cpu_percent,
                memory_bytes: reading.map(|(_, usage)| usage.memory),
                memory_limit_bytes: counts.limits.memory_bytes,
                busy_limit_ms: counts.limits.busy_ms,
                running_since,
                restarts: counts.restarts,
                last_restart: counts.last_restart.clone(),
                timeouts: counts.timeouts,
            },
            events: counts
                .events
                .iter()
                .map(|seen| PluginEventSeen {
                    kind: seen.kind.clone(),
                    at: seen.at,
                })
                .collect(),
        }
    }
}

impl Counts {
    /// The counts of `name`, begun at its first call while there is room.
    fn method(&mut self, name: &str) -> Option<&mut Method> {
        let name = cut(name);
        if !self.methods.contains_key(name) {
            if self.methods.len() >= MAX_NAMES {
                return None;
            }
            self.methods.insert(name.to_owned(), Method::default());
        }
        self.methods.get_mut(name)
    }

    /// The share of one core the process used since the reading before, in percent; the
    /// reading becomes the base for the next.
    fn share(
        &mut self,
        reading: Option<(&ProcessIdentity, ProcessUsage)>,
        now: Instant,
    ) -> Option<f64> {
        let Some((process, usage)) = reading else {
            self.base = None;
            return None;
        };
        if let Some(base) = self
            .base
            .as_mut()
            .filter(|base| base.process.is_same_process(process))
        {
            let wall = now.saturating_duration_since(base.at);
            if wall < MIN_SPAN {
                return base.percent;
            }
            let used = usage.cpu_time.saturating_sub(base.cpu_time);
            base.at = now;
            base.cpu_time = usage.cpu_time;
            base.percent = Some(used.as_secs_f64() / wall.as_secs_f64() * 100.0);
            return base.percent;
        }
        // The first reading of this process: a later one measures from it.
        self.base = Some(Base {
            process: process.clone(),
            at: now,
            cpu_time: usage.cpu_time,
            percent: None,
        });
        None
    }

    /// The most called first.
    fn methods(&self) -> Vec<PluginMethodUsage> {
        let mut methods: Vec<PluginMethodUsage> = self
            .methods
            .iter()
            .map(|(name, method)| PluginMethodUsage {
                method: name.clone(),
                calls: method.calls,
                denied: method.denials(),
                rate_limited: method.rate_limited,
            })
            .collect();
        methods.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.method.cmp(&b.method)));
        methods
    }
}

impl Method {
    /// By the code they were answered with and its `reason`, such as `denied:no_force`; the
    /// most frequent first.
    fn denials(&self) -> Vec<PluginDenial> {
        let mut denials: Vec<PluginDenial> = self
            .denied
            .iter()
            .map(|denial| PluginDenial {
                reason: match &denial.reason {
                    Some(reason) => format!("{}:{reason}", denial.code.as_str()),
                    None => denial.code.as_str().to_owned(),
                },
                count: denial.count,
            })
            .collect();
        denials.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.reason.cmp(&b.reason)));
        denials
    }
}

/// `name` up to [`MAX_NAME_BYTES`], cut on a character.
fn cut(name: &str) -> &str {
    if name.len() <= MAX_NAME_BYTES {
        return name;
    }
    let mut end = MAX_NAME_BYTES;
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
