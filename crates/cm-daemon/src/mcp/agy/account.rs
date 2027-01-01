//! Keeps the app's plugin of an account's agy as it is to be: its servers whenever those change,
//! and written anew in every start of Linux, whatever is left of the one before.

use std::collections::BTreeSet;
use std::future::Future;
use std::time::Duration;

use cm_instance::{AgyInstall, AgyTools};
use cm_proto::ApiError;
use tokio::sync::watch;
use tokio::time::MissedTickBehavior;

use super::spelling;
use crate::mcp::{AccountBridge, McpHost, SessionTools};

/// What this app changes is heard of at once; this is for the files of this computer that name
/// servers, and for plugins.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// Has `write` put the servers of `bridge`'s account into Linux, and again whenever they are
/// others, while its agy is installed. What fails is tried again at the next look. Returns only
/// once the account is gone.
///
/// The first time it does not wait for the hub, unlike with Codex: the hook and what agy is told
/// are written with the servers, and are not to be late because the way to this computer is.
pub(crate) async fn keep<Written>(
    host: &McpHost,
    bridge: &AccountBridge,
    install: watch::Receiver<AgyInstall>,
    write: impl Fn(AgyTools) -> Written,
) where
    Written: Future<Output = Result<(), String>>,
{
    looking(LOOK_EVERY, host, bridge, install, write).await;
}

pub(super) async fn looking<Written>(
    every: Duration,
    host: &McpHost,
    bridge: &AccountBridge,
    mut install: watch::Receiver<AgyInstall>,
    write: impl Fn(AgyTools) -> Written,
) where
    Written: Future<Output = Result<(), String>>,
{
    let instance = bridge.instance;
    let (mut changes, mut hub) = (host.changes(), bridge.hub_runs());
    let mut looks = tokio::time::interval(every);
    looks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut held = None;
    loop {
        let heard = tokio::select! {
            _ = looks.tick() => Ok(()),
            changed = changes.changed() => changed,
            changed = hub.changed() => changed,
            changed = install.changed() => changed,
        };
        if heard.is_err() {
            return;
        }
        if !matches!(*install.borrow_and_update(), AgyInstall::Ready { .. }) {
            // Taking agy out takes the plugin along.
            held = None;
            continue;
        }
        // Without it the servers it forwards look as if they were gone.
        if held.is_some() && !*hub.borrow_and_update() {
            continue;
        }
        let tools = match host.agy_tools(bridge).await {
            Ok(tools) => tools,
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "cannot read the MCP settings; the account's agy keeps the servers it has");
                continue;
            }
        };
        if held.as_ref() == Some(&tools) {
            continue;
        }
        match write(tools.clone()).await {
            Ok(()) => {
                let servers = tools.servers.len();
                tracing::info!(%instance, servers, "gave the account's agy its tools");
                held = Some(tools);
            }
            Err(error) => {
                tracing::warn!(%instance, %error, "could not give the account's agy its tools");
            }
        }
    }
}

impl McpHost {
    async fn agy_tools(&self, bridge: &AccountBridge) -> Result<AgyTools, ApiError> {
        let loaded = self.load(true).await?;
        let tools = SessionTools {
            developer: true,
            ..SessionTools::default()
        };
        // None is taken: what the person has in agy's own `mcp_config.json` can be called the
        // same, as the plugin's servers go by the plugin's name as well.
        let nothing = BTreeSet::new();
        let offer = self.offer(bridge, &loaded, None, &nothing, tools).await;
        Ok(spelling::tools(offer))
    }
}
