//! Keeps an account's hub running while its Linux does (`docs/mcp.md`): one that ended is started
//! again after a pause, which grows each time it ends early. Not while a conversation waits to
//! open, which nothing gives its servers before a hub runs.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{AccountBridge, Ended, GuestPipe, Launcher, McpHost, serve};

/// From the end of one hub to the next start, at the least.
const FIRST_PAUSE: Duration = Duration::from_secs(2);
const MAX_PAUSE: Duration = Duration::from_secs(300);
/// A hub that ran this long counts as healthy: the next restart comes quickly again.
const HEALTHY_RUN: Duration = Duration::from_secs(120);

/// Has `open` start `bridge`'s hub over and over, and serves each until it ends. Returns only
/// when `open` finds the account gone.
pub(crate) async fn keep_hub<Opened>(
    bridge: &Arc<AccountBridge>,
    host: &Arc<McpHost>,
    launcher: &Arc<dyn Launcher>,
    connections: &CancellationToken,
    open: impl Fn() -> Opened,
) where
    Opened: Future<Output = Option<Result<GuestPipe, String>>>,
{
    let instance = bridge.instance;
    let mut pause = FIRST_PAUSE;
    while let Some(opened) = open().await {
        let started = Instant::now();
        let ended = match opened {
            Ok(hub) => {
                let (bridge, host) = (Arc::clone(bridge), Arc::clone(host));
                Ok(serve(hub, bridge, host, Arc::clone(launcher), connections.clone()).await)
            }
            Err(error) => Err(error),
        };
        let is_healthy = started.elapsed() >= HEALTHY_RUN;
        if is_healthy || bridge.is_waited_for() {
            pause = FIRST_PAUSE;
        }
        let pause_s = pause.as_secs();
        match ended {
            Ok(Ended::Exited) if is_healthy => {
                tracing::info!(%instance, "the MCP hub ended; starting it again");
            }
            Ok(Ended::Exited) => {
                tracing::warn!(%instance, pause_s, "the MCP hub ended early");
            }
            Ok(Ended::Broken(reason)) => {
                tracing::warn!(%instance, reason, pause_s, "stopped an MCP hub that misbehaved");
            }
            Err(error) => {
                tracing::warn!(%instance, %error, pause_s, "could not start the MCP hub");
            }
        }
        let next = Instant::now() + pause;
        tokio::time::sleep(FIRST_PAUSE).await;
        tokio::select! {
            biased;
            () = bridge.until_waited_for() => {}
            () = tokio::time::sleep_until(next) => pause = (pause * 2).min(MAX_PAUSE),
        }
    }
}
