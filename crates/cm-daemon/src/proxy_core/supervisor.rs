//! The life of one core: launch, restart with growing pauses after a crash while anyone
//! holds a lease, stop once nobody has for the idle time (at once for drafts) or when the
//! daemon closes.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::ApiError;
use tokio::time::Instant;

use super::config::Node;
use super::launch::LaunchError;
use super::{Core, CoreState, Shared, core_failed};

/// Pauses before relaunching a core that crashed or failed to come back.
const BACKOFF: [Duration; 5] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
];
/// A core that ran this long without crashing starts over at the shortest pause.
const STABLE: Duration = Duration::from_secs(60);

pub(super) async fn run(shared: Arc<Shared>, core: Arc<Core>, node: Node) {
    let mut has_run = false;
    let mut failures = 0usize;
    loop {
        let launched = tokio::select! {
            launched = shared.launcher.launch(&node) => launched,
            () = shared.closing.cancelled() => {
                shared.finish(&core, CoreState::Stopped);
                return;
            }
        };
        match launched {
            Ok(mut running) => {
                has_run = true;
                tracing::info!(core = core.id, pid = ?running.process.pid(), "the proxy engine started");
                core.state
                    .send_replace(CoreState::Running(running.endpoint.clone()));
                let started = Instant::now();
                let exit = tokio::select! {
                    exit = running.process.exited() => Some(exit),
                    () = idle(&shared, &core) => None,
                    () = shared.closing.cancelled() => None,
                };
                let Some(exit) = exit else {
                    running.process.stop().await;
                    shared.finish(&core, CoreState::Stopped);
                    tracing::info!(core = core.id, "the proxy engine stopped");
                    return;
                };
                tracing::warn!(
                    core = core.id,
                    status = ?exit.status,
                    output_bytes = exit.output.bytes,
                    output = exit.output.kind.as_str(),
                    "the proxy engine exited"
                );
                if started.elapsed() >= STABLE {
                    failures = 0;
                }
            }
            Err(error) => {
                log_failure(&core, &error);
                if !has_run {
                    shared.finish(&core, CoreState::Failed(api_error(&error)));
                    return;
                }
            }
        }
        core.state.send_replace(CoreState::Restarting);
        let delay = BACKOFF[failures.min(BACKOFF.len() - 1)];
        failures += 1;
        tokio::select! {
            () = tokio::time::sleep(delay) => {}
            () = core.retry.notified() => {}
            () = unused(&shared, &core) => {
                shared.finish(&core, CoreState::Stopped);
                return;
            }
            () = shared.closing.cancelled() => {
                shared.finish(&core, CoreState::Stopped);
                return;
            }
        }
    }
}

/// Completes once nobody has held a lease for the idle time and the core has left the
/// registry, so no new lease can find it.
async fn idle(shared: &Shared, core: &Arc<Core>) {
    let pause = if core.key.owner.is_draft() {
        Duration::ZERO
    } else {
        shared.idle
    };
    let mut leases = core.leases.subscribe();
    loop {
        let _ = leases.wait_for(|count| *count == 0).await;
        let is_expired = tokio::select! {
            () = tokio::time::sleep(pause) => true,
            _ = leases.wait_for(|count| *count > 0) => false,
        };
        if is_expired && shared.retire(core) {
            return;
        }
    }
}

/// Completes once nobody holds a lease and the core has left the registry.
async fn unused(shared: &Shared, core: &Arc<Core>) {
    let mut leases = core.leases.subscribe();
    loop {
        let _ = leases.wait_for(|count| *count == 0).await;
        if shared.retire(core) {
            return;
        }
        let _ = leases.wait_for(|count| *count > 0).await;
    }
}

fn log_failure(core: &Core, error: &LaunchError) {
    match error {
        LaunchError::Exited(exit) => tracing::warn!(
            core = core.id,
            status = ?exit.status,
            output_bytes = exit.output.bytes,
            output = exit.output.kind.as_str(),
            "the proxy engine stopped while starting"
        ),
        other => tracing::warn!(
            core = core.id,
            error = %crate::errors::Chain(other),
            "the proxy engine could not start"
        ),
    }
}

fn api_error(error: &LaunchError) -> ApiError {
    match error {
        LaunchError::Missing => core_failed("the proxy engine is not installed"),
        LaunchError::Exited(_) | LaunchError::Config(_) => {
            core_failed("the proxy engine refused the proxy's settings")
        }
        LaunchError::NotReady => core_failed("the proxy engine did not answer in time"),
        LaunchError::Port(_) | LaunchError::PortsTaken => {
            core_failed("the proxy engine found no free local port")
        }
        LaunchError::Random(_) | LaunchError::Spawn(_) => {
            core_failed("the proxy engine could not be started")
        }
    }
}
