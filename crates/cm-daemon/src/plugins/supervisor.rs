//! Keeping one plugin running: start its program, open its channel, invoke its start, and when
//! it ends unasked, start it again after a pause that doubles with each failure in a row.

use std::sync::Arc;
use std::time::Duration;

use cm_platform::ProcessIdentity;
use cm_plugin_channel::LogLevel;
use cm_plugin_channel::exports::{
    AttachKind, LIFECYCLE_START, LIFECYCLE_STOP, StartArgs, StartConfig,
};
use jiff::Timestamp;
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::calls::Context;
use super::channel::{self, Channel, Expected};
use super::gate::Gate;
use super::host::{Caller, Host};
use super::http::Network;
use super::process::{Launch, LaunchError, Process};
use super::services::Services;
use super::storage::Storage;
use super::{Entry, PluginState, StartError};

pub(crate) const START_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const KILL_AFTER: Duration = Duration::from_secs(3);
/// Running this long without failing forgets the failures before.
const HEALTHY: Duration = Duration::from_secs(10 * 60);
/// Failures in a row after which the plugin is left stopped.
pub(crate) const MAX_FAILURES: u32 = 10;
const MAX_PAUSE: Duration = Duration::from_secs(5 * 60);

/// The pause before the next start after `failures` failures in a row.
pub(crate) fn pause(failures: u32) -> Duration {
    let doubled = 1u64
        .checked_shl(failures.saturating_sub(1))
        .unwrap_or(u64::MAX);
    Duration::from_secs(doubled).min(MAX_PAUSE)
}

/// How one run ended.
enum Ended {
    /// Asked to stop.
    Stopped,
    Failed {
        reason: String,
        ran_for: Duration,
        /// Starting it again would fail the same way.
        is_final: bool,
    },
}

pub(super) async fn supervise(
    entry: Arc<Entry>,
    host: Arc<dyn Host>,
    launcher: Arc<dyn Launch>,
    first: oneshot::Sender<Result<(), StartError>>,
) {
    let mut first = Some(first);
    let mut failures: u32 = 0;
    loop {
        entry.set_state(PluginState::Starting, failures);
        let ended = run(&entry, &host, launcher.as_ref(), &mut first).await;
        *entry.lock_channel() = None;
        entry.official.windows.run_ended(&entry.spec.id);
        let (reason, ran_for, is_final) = match ended {
            Ended::Stopped => {
                host.end_conversations(&entry.spec.id).await;
                break;
            }
            Ended::Failed {
                reason,
                ran_for,
                is_final,
            } => (reason, ran_for, is_final),
        };
        entry
            .log
            .write(LogLevel::Error, &format!("the plugin stopped: {reason}"));
        if ran_for >= HEALTHY {
            failures = 0;
        }
        failures += 1;
        let is_over = is_final || failures >= MAX_FAILURES;
        let wait = pause(failures);
        let retry = Instant::now() + wait;
        let state = if is_over {
            PluginState::Failed {
                reason: reason.clone(),
            }
        } else {
            let retry_at = Timestamp::now()
                .checked_add(jiff::SignedDuration::try_from(wait).unwrap_or_default())
                .unwrap_or_else(|_| Timestamp::now());
            PluginState::Waiting {
                reason: reason.clone(),
                retry_at,
            }
        };
        // The status says what comes next before its conversations end, which takes seconds, and
        // before whoever waits for the first start hears.
        entry.set_state(state, failures);
        // No conversation it opened goes on without it (`chat::plugin_chats`).
        host.end_conversations(&entry.spec.id).await;
        if let Some(first) = first.take() {
            let _ = first.send(Err(StartError::Failed(reason.clone())));
        }
        if is_over {
            return;
        }
        tokio::select! {
            () = tokio::time::sleep_until(retry) => {}
            () = entry.stop.cancelled() => break,
        }
        entry.usage.restarted(&reason);
    }
    entry.set_state(PluginState::Stopped, failures);
}

fn context(entry: &Entry, host: &Arc<dyn Host>, process: Option<ProcessIdentity>) -> Arc<Context> {
    let spec = &entry.spec;
    let grant = Arc::new(spec.grant.clone());
    Arc::new(Context {
        gate: Gate::new(Arc::clone(&grant), spec.program.kind(), Arc::clone(host)),
        host: Arc::clone(host),
        caller: Caller::new(cm_proto::PluginActor {
            id: spec.id.clone(),
            slug: spec.slug.clone(),
            name: spec.name.clone(),
        }),
        log: Arc::clone(&entry.log),
        usage: Arc::clone(&entry.usage),
        services: Services {
            plugin: spec.id.clone(),
            slug: spec.slug.clone(),
            name: spec.name.clone(),
            names: spec.names.clone(),
            pages: spec.pages.clone(),
            floating: spec.floating.clone(),
            network: Network::new(grant.domains().to_vec()),
            storage: Storage::new(spec.data.clone(), grant.tier()),
        },
        shared: Arc::clone(&entry.shared),
        official: Arc::clone(&entry.official),
        process,
        stop: entry.stop.clone(),
    })
}

fn start_args(entry: &Entry, host: &dyn Host) -> serde_json::Value {
    let spec = &entry.spec;
    let config = StartConfig {
        plugin: spec.slug.clone(),
        version: spec.version.clone(),
        kind: spec.grant.kind(),
        accounts: match spec.grant.kind() {
            AttachKind::App => Vec::new(),
            AttachKind::Account => spec
                .grant
                .accounts()
                .map(|account| account.to_string())
                .collect(),
        },
        permissions: spec.grant.names(),
        language: host.language(),
    };
    let config = serde_json::to_string(&config).unwrap_or_default();
    serde_json::to_value(StartArgs { config }).unwrap_or_default()
}

async fn run(
    entry: &Arc<Entry>,
    host: &Arc<dyn Host>,
    launcher: &dyn Launch,
    first: &mut Option<oneshot::Sender<Result<(), StartError>>>,
) -> Ended {
    let failed = |reason: String| Ended::Failed {
        reason,
        ran_for: Duration::ZERO,
        is_final: false,
    };
    let launched = tokio::select! {
        launched = launcher.launch(&entry.spec) => launched,
        () = entry.stop.cancelled() => return Ended::Stopped,
    };
    let mut launched = match launched {
        Ok(launched) => launched,
        Err(error) => {
            let is_final = matches!(error, LaunchError::Altered);
            if is_final {
                tracing::warn!(
                    plugin = %entry.spec.slug,
                    "a plugin's program is not the file the store signed, so it does not start"
                );
            }
            return Ended::Failed {
                reason: format!("the program could not start: {error}"),
                ran_for: Duration::ZERO,
                is_final,
            };
        }
    };
    if let Some(errors) = launched.errors.take() {
        let log = Arc::clone(&entry.log);
        tokio::spawn(async move { super::log::pump_stderr(errors, &log).await });
    }
    let mut process = launched.process;
    let expected = Expected {
        slug: entry.spec.slug.clone(),
        version: entry.spec.version.clone(),
        kind: entry.spec.program.kind(),
    };
    let context = context(entry, host, process.identity());
    // Whatever this run's calls still start once it ends is ended at once (`chat::handlers`).
    let _ended = context.caller.ended.clone().drop_guard();
    let opened = tokio::select! {
        opened = channel::open(launched.output, launched.input, &expected, context) => opened,
        () = entry.stop.cancelled() => {
            process.kill().await;
            return Ended::Stopped;
        }
    };
    let channel = match opened {
        Ok(channel) => channel,
        Err(error) => {
            process.kill().await;
            return failed(error.to_string());
        }
    };
    *entry.lock_channel() = Some(Arc::clone(&channel));
    let started = tokio::select! {
        started = channel.invoke(LIFECYCLE_START, start_args(entry, host.as_ref()), START_TIMEOUT) => started,
        how = process.wait() => {
            channel.close();
            return failed(how);
        }
        () = entry.stop.cancelled() => {
            stop(&channel, process.as_mut()).await;
            return Ended::Stopped;
        }
    };
    if let Err(error) = started {
        channel.close();
        process.kill().await;
        return failed(format!("its start failed: {error}"));
    }
    entry.set_running(launched.pid, process.identity());
    if let Some(first) = first.take() {
        let _ = first.send(Ok(()));
    }
    let since = Instant::now();
    let reason = tokio::select! {
        how = process.wait() => {
            channel.close();
            how
        }
        () = channel.closed() => {
            process.kill().await;
            "its channel closed".to_owned()
        }
        () = entry.stop.cancelled() => {
            stop(&channel, process.as_mut()).await;
            return Ended::Stopped;
        }
    };
    Ended::Failed {
        reason,
        ran_for: since.elapsed(),
        is_final: false,
    }
}

/// Asks the plugin to stop, closes its input, and ends the program if it is still there.
async fn stop(channel: &Channel, process: &mut dyn Process) {
    if !channel.is_closed() {
        let _ = channel
            .invoke(LIFECYCLE_STOP, serde_json::json!({}), STOP_TIMEOUT)
            .await;
    }
    channel.close();
    if tokio::time::timeout(KILL_AFTER, process.wait())
        .await
        .is_err()
    {
        process.kill().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_double_up_to_five_minutes() {
        let pauses: Vec<u64> = (1..=12).map(|n| pause(n).as_secs()).collect();
        assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]);
        assert_eq!(pause(100), MAX_PAUSE);
    }
}
