//! What developer mode reads of a plugin, through a real channel, gate and supervisor with
//! pretend programs: its log by number, and its usage.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::ProxyId;
use cm_platform::{ProcessIdentity, ProcessUsage};
use cm_plugin_channel::exports::{AttachKind, TOOLS_LIST};
use cm_plugin_channel::testing::{Delivery, FakePlugin, hello, lifecycle_answers};
use cm_plugin_channel::{ApiError, ErrorCode, LogLevel};
use cm_proto::{
    DevLogs, Event, MAX_PLUGIN_USAGE_EVENTS, PluginDenial, PluginGrantEnd, PluginMethodUsage,
    PluginResources, Removed,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::fakes::{PLUGIN_ID, Run, SLUG, Script, alice, grant, spec};
use crate::plugins::usage::Meter;
use crate::plugins::{InvokeError, PluginState};

/// Writes `message` to the plugin's log. Frames are taken in order, so once the call after it
/// is answered, the line is in.
async fn write(plugin: &FakePlugin, message: &str) {
    plugin.log(LogLevel::Info, message);
    plugin.call("storage.keys", json!({})).await.unwrap();
}

fn numbered(logs: &DevLogs) -> Vec<(u64, String)> {
    logs.lines
        .iter()
        .map(|line| (line.seq, line.message.clone()))
        .collect()
}

async fn running(run: &Run) {
    let mut watch = run.plugins.watch(PLUGIN_ID).unwrap();
    watch
        .wait_for(|status| matches!(status.state, PluginState::Running { .. }))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_log_goes_on_across_restarts_and_starts_until_forgotten() {
    let mut run = Run::start(grant(AttachKind::App, &[], &[])).await;
    assert!(run.plugins.dev_logs("another", None).is_none());
    write(&run.plugin, "first run").await;
    // It ends by itself, and the supervisor starts it again.
    run.exit.cancel();
    let second = run.started.recv().await.unwrap();
    running(&run).await;
    write(&second.plugin, "second run").await;
    let logs = run.plugins.dev_logs(PLUGIN_ID, None).unwrap();
    let stopped = logs.lines[1].message.clone();
    assert!(stopped.starts_with("the plugin stopped: "), "{stopped}");
    assert_eq!(
        numbered(&logs),
        [
            (1, "first run".to_owned()),
            (2, stopped),
            (3, "second run".to_owned())
        ]
    );
    assert_eq!((logs.last, logs.skipped), (3, false));

    // Stopped, it is still there; started again with another version, it goes on.
    run.plugins
        .stop(PLUGIN_ID, PluginGrantEnd::PluginStopped)
        .await;
    assert_eq!(
        run.plugins
            .dev_logs(PLUGIN_ID, Some(2))
            .unwrap()
            .lines
            .len(),
        1
    );
    assert_eq!(run.plugins.log(PLUGIN_ID, 1)[0].message, "second run");
    let mut newer = spec(grant(AttachKind::App, &[], &[]), run.folder.path());
    newer.version = "1.1.0".to_owned();
    let mut greeting = hello(SLUG);
    greeting.version = newer.version.clone();
    run.launcher.then(Script::Plugin {
        hello: greeting,
        answers: lifecycle_answers(),
    });
    run.plugins.start(newer).await.unwrap();
    let third = run.started.recv().await.unwrap();
    write(&third.plugin, "third run").await;
    let followed = run.plugins.dev_logs(PLUGIN_ID, Some(3)).unwrap();
    assert_eq!(numbered(&followed), [(4, "third run".to_owned())]);
    assert_eq!((followed.last, followed.skipped), (4, false));

    // Removed: nothing is kept, and a start after that begins anew.
    run.plugins
        .stop(PLUGIN_ID, PluginGrantEnd::PluginStopped)
        .await;
    run.plugins.forget(PLUGIN_ID);
    assert!(run.plugins.dev_logs(PLUGIN_ID, None).is_none());
    assert!(run.plugins.usage(PLUGIN_ID).is_none());
    assert!(run.plugins.log(PLUGIN_ID, 10).is_empty());
    let again = spec(grant(AttachKind::App, &[], &[]), run.folder.path());
    run.plugins.start(again).await.unwrap();
    let fourth = run.started.recv().await.unwrap();
    write(&fourth.plugin, "anew").await;
    let anew = run.plugins.dev_logs(PLUGIN_ID, None).unwrap();
    assert_eq!(numbered(&anew), [(1, "anew".to_owned())]);
}

fn code(outcome: Result<Value, ApiError>) -> ErrorCode {
    outcome.unwrap_err().code
}

fn method(name: &str, calls: u64, denied: &[(&str, u64)], rate_limited: u64) -> PluginMethodUsage {
    PluginMethodUsage {
        method: name.to_owned(),
        calls,
        denied: denied
            .iter()
            .map(|(reason, count)| PluginDenial {
                reason: (*reason).to_owned(),
                count: *count,
            })
            .collect(),
        rate_limited,
    }
}

#[tokio::test(start_paused = true)]
async fn calls_are_counted_with_why_the_gate_refused_them() {
    let permissions = ["accounts.read", "accounts.control"];
    let run = Run::start(grant(AttachKind::App, &permissions, &[])).await;
    let plugin = &run.plugin;
    // Not granted, twice; not there; and an account not found, which is no refusal.
    for _ in 0..2 {
        let refused = plugin.call("proxies.list", Value::Null).await;
        assert_eq!(code(refused), ErrorCode::Denied);
    }
    let missing = plugin.call("nothing.here", Value::Null).await;
    assert_eq!(code(missing), ErrorCode::Unavailable);
    let nobody = plugin
        .call("accounts.get", json!({ "instance": "nobody" }))
        .await;
    assert_eq!(code(nobody), ErrorCode::NotFound);
    // A check's refusal says why.
    let force = json!({ "instance": "alice", "force": true });
    let forced = plugin.call("accounts.stop", force).await.unwrap_err();
    assert_eq!(
        forced.params.get("reason").map(String::as_str),
        Some("no_force")
    );
    // Past its rate: `read` calls are 20 a second.
    let mut answered = 0;
    let limited = loop {
        match plugin.call("accounts.list", Value::Null).await {
            Ok(_) => answered += 1,
            Err(error) => break error,
        }
        assert!(answered <= 20, "never limited");
    };
    assert_eq!(limited.code, ErrorCode::RateLimited);
    // A subscription is refused at the event it may not hear.
    let refused = plugin
        .subscribe(&["accounts.changed", "proxies.changed"])
        .await;
    assert_eq!(
        refused.err().map(|error| error.code),
        Some(ErrorCode::Denied)
    );
    plugin
        .subscribe(&["accounts.changed", "accounts.changed"])
        .await
        .unwrap();

    let usage = run.plugins.usage(PLUGIN_ID).unwrap();
    assert_eq!(usage.plugin, PLUGIN_ID);
    assert_eq!(
        usage.methods,
        [
            method("accounts.list", answered + 1, &[], 1),
            method("accounts.changed", 2, &[], 0),
            method("proxies.list", 2, &[("denied", 2)], 0),
            method("accounts.get", 1, &[], 0),
            method("accounts.stop", 1, &[("denied:no_force", 1)], 0),
            method("nothing.here", 1, &[("unavailable", 1)], 0),
            method("proxies.changed", 1, &[("denied", 1)], 0),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn the_newest_events_are_kept_by_name_and_time_only() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read", "proxies"], &[])).await;
    let mut subscription = run
        .plugin
        .subscribe(&["accounts.removed", "proxies.removed"])
        .await
        .unwrap();
    let older = MAX_PLUGIN_USAGE_EVENTS + 9;
    for _ in 0..older {
        run.host
            .emit(Event::InstanceRemoved(Removed { id: alice() }));
    }
    let proxy = ProxyId::generate();
    run.host.emit(Event::ProxyRemoved(Removed { id: proxy }));
    for _ in 0..=older {
        let delivered = subscription.next().await;
        assert!(
            matches!(delivered, Some(Delivery::Event(_))),
            "{delivered:?}"
        );
    }
    let events = run.plugins.usage(PLUGIN_ID).unwrap().events;
    assert_eq!(events.len(), MAX_PLUGIN_USAGE_EVENTS);
    assert_eq!(events[0].kind, "proxies.removed");
    assert!(
        events[1..]
            .iter()
            .all(|seen| seen.kind == "accounts.removed")
    );
    assert!(events.windows(2).all(|pair| pair[0].at >= pair[1].at));
}

/// Readings as the test sets them, and the processes it was asked about.
#[derive(Default)]
struct FakeMeter {
    reading: Mutex<Option<ProcessUsage>>,
    read: Mutex<Vec<u32>>,
}

impl FakeMeter {
    fn set(&self, cpu_millis: u64, memory: u64) {
        *self.reading.lock().unwrap() = Some(ProcessUsage {
            cpu_time: Duration::from_millis(cpu_millis),
            memory,
        });
    }
}

impl Meter for FakeMeter {
    fn read(&self, process: &ProcessIdentity) -> Option<ProcessUsage> {
        self.read.lock().unwrap().push(process.pid);
        *self.reading.lock().unwrap()
    }
}

fn resources(run: &Run) -> PluginResources {
    run.plugins.usage(PLUGIN_ID).unwrap().resources
}

#[tokio::test(start_paused = true)]
async fn resources_come_from_two_readings_and_the_supervisor() {
    let mut run = Run::start(grant(AttachKind::App, &[], &[])).await;
    let meter = Arc::new(FakeMeter::default());
    run.plugins.meter = meter.clone();
    meter.set(1000, 40 << 20);
    let first = resources(&run);
    assert_eq!(
        (first.cpu_percent, first.memory_bytes),
        (None, Some(40 << 20))
    );
    assert_eq!(
        (first.memory_limit_bytes, first.busy_limit_ms),
        (Some(256 << 20), Some(30_000))
    );
    assert!(first.running_since.is_some());
    // 1.5 seconds of the processor in 2 seconds.
    tokio::time::advance(Duration::from_secs(2)).await;
    meter.set(2500, 48 << 20);
    let second = resources(&run);
    assert_eq!(
        (second.cpu_percent, second.memory_bytes),
        (Some(75.0), Some(48 << 20))
    );
    // Too soon after that for a share of its own.
    tokio::time::advance(Duration::from_millis(50)).await;
    meter.set(2510, 48 << 20);
    assert_eq!(resources(&run).cpu_percent, Some(75.0));

    let late = run.plugins.invoke(PLUGIN_ID, TOOLS_LIST, json!({})).await;
    assert!(matches!(late, Err(InvokeError::Timeout)));
    // The program ends by itself; the next one is another process, read anew.
    run.exit.cancel();
    run.started.recv().await.unwrap();
    running(&run).await;
    let restarted = resources(&run);
    assert_eq!(
        (
            restarted.timeouts,
            restarted.restarts,
            restarted.cpu_percent
        ),
        (1, 1, None)
    );
    let reason = restarted.last_restart.unwrap().reason;
    let said = format!("the plugin stopped: {reason}");
    let log = run.plugins.log(PLUGIN_ID, 10);
    assert!(log.iter().any(|line| line.message == said), "{log:?}");
    assert_eq!(*meter.read.lock().unwrap(), [1001, 1001, 1001, 1002]);

    // Stopped, nothing runs to be read; what it may use and its restarts stay.
    run.plugins
        .stop(PLUGIN_ID, PluginGrantEnd::PluginStopped)
        .await;
    let stopped = resources(&run);
    assert_eq!(
        (
            stopped.cpu_percent,
            stopped.memory_bytes,
            stopped.running_since
        ),
        (None, None, None)
    );
    assert_eq!(
        (stopped.memory_limit_bytes, stopped.restarts),
        (Some(256 << 20), 1)
    );
}
