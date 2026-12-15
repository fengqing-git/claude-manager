//! Each running account's MCP hub (`docs/mcp.md`): started when Linux is ready, started again
//! after a pause if it ends while Linux runs, and every connection it carried ended when Linux
//! stops. The hub and its connections never count as activity.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_instance::{InstanceState, MCP_BRIDGE, MCP_FILES, MCP_REGISTRATION, SessionCommand};
use cm_model::SessionId;
use futures::future::BoxFuture;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::RealAccount;
use crate::errors::Chain;
use crate::mcp::{self, Ended, GuestPipe, GuestProcess, Launcher};

const FIRST_PAUSE: Duration = Duration::from_secs(2);
const MAX_PAUSE: Duration = Duration::from_secs(300);
/// A hub that ran this long counts as healthy: the next restart comes quickly again.
const HEALTHY_RUN: Duration = Duration::from_secs(120);
/// How long preparing a session's MCP servers may hold up its start.
const PREPARE_LIMIT: Duration = Duration::from_secs(15);

/// Starts bridge programs in the account's Linux, as long as the account exists.
struct AccountLauncher(Weak<RealAccount>);

impl Launcher for AccountLauncher {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        let account = self.0.clone();
        Box::pin(async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let label = if matches!(
                argv.first().map(String::as_str),
                Some(MCP_REGISTRATION | MCP_FILES)
            ) {
                "registration"
            } else if argv.get(1).map(String::as_str) == Some("attach") {
                "attach"
            } else {
                "write-config"
            };
            let handle = account
                .runtime
                .open_service(argv)
                .await
                .map_err(|error| Chain(&error).to_string())?;
            Ok(mcp::from_session(handle, label))
        })
    }

    fn spawn(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        let account = self.0.clone();
        Box::pin(async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let handle = account
                .runtime
                .open_service(argv)
                .await
                .map_err(|error| Chain(&error).to_string())?;
            Ok(mcp::process_from_session(handle))
        })
    }
}

/// Follows the account's Linux until the account goes away.
pub(super) fn spawn(account: &Arc<RealAccount>) {
    let states = account.runtime.state();
    tokio::spawn(follow(
        Arc::downgrade(account),
        states,
        account.closing.clone(),
    ));
}

async fn follow(
    account: Weak<RealAccount>,
    mut states: watch::Receiver<InstanceState>,
    closing: CancellationToken,
) {
    loop {
        if !wait_until(&mut states, &closing, true).await {
            return;
        }
        let connections = closing.child_token();
        let is_open = tokio::select! {
            () = run_hubs(account.clone(), connections.clone()) => false,
            is_open = wait_until(&mut states, &closing, false) => is_open,
        };
        connections.cancel();
        if !is_open {
            return;
        }
    }
}

/// Waits until Linux is ready, or no longer is; `false` once the account is closing.
async fn wait_until(
    states: &mut watch::Receiver<InstanceState>,
    closing: &CancellationToken,
    is_ready: bool,
) -> bool {
    tokio::select! {
        () = closing.cancelled() => false,
        result = states.wait_for(|state| state.is_ready() == is_ready) => result.is_ok(),
    }
}

/// Runs the hub over and over, pausing longer each time it ends early; returns only when the
/// account is gone.
async fn run_hubs(account: Weak<RealAccount>, connections: CancellationToken) {
    let mut pause = FIRST_PAUSE;
    loop {
        let Some(current) = account.upgrade() else {
            return;
        };
        let (host, bridge, instance) = (
            Arc::clone(&current.services.mcp),
            Arc::clone(&current.mcp),
            current.id,
        );
        let opened = current
            .runtime
            .open_service(vec![MCP_BRIDGE.to_owned(), "hub".to_owned()])
            .await;
        drop(current);
        let started = Instant::now();
        match opened {
            Ok(handle) => {
                let launcher: Arc<dyn Launcher> = Arc::new(AccountLauncher(account.clone()));
                let hub = mcp::from_session(handle, "hub");
                match mcp::serve(hub, bridge, host, launcher, connections.clone()).await {
                    Ended::Exited if started.elapsed() >= HEALTHY_RUN => {
                        tracing::info!(%instance, "the MCP hub ended; starting it again");
                    }
                    Ended::Exited => {
                        tracing::warn!(%instance, pause_s = pause.as_secs(), "the MCP hub ended early");
                    }
                    Ended::Broken(reason) => {
                        tracing::warn!(%instance, reason, pause_s = pause.as_secs(), "stopped an MCP hub that misbehaved");
                    }
                }
            }
            Err(error) => {
                tracing::warn!(%instance, error = %Chain(&error), pause_s = pause.as_secs(), "could not start the MCP hub");
            }
        }
        if started.elapsed() >= HEALTHY_RUN {
            pause = FIRST_PAUSE;
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(MAX_PAUSE);
    }
}

impl RealAccount {
    /// Synchronizes persistent registration before starting Claude, then supplies the
    /// precise cwd scope through `--mcp-config` as well. Preparation has a bounded wait.
    pub(super) async fn with_mcp(
        self: &Arc<Self>,
        mut request: cm_instance::SessionRequest,
        session: SessionId,
        task_tools: Option<String>,
        lead_tools: Option<String>,
    ) -> cm_instance::SessionRequest {
        let SessionCommand::Claude(args) = &mut request.command else {
            return request;
        };
        let developer = crate::mcp::builtin_developer::is_mounted(args);
        let launcher = AccountLauncher(Arc::downgrade(self));
        let name = format!("session-{session}");
        let preparing = self.services.mcp.session_config(
            &self.mcp,
            &launcher,
            &request.cwd,
            &name,
            crate::mcp::SessionTools {
                task: task_tools.as_deref(),
                lead: lead_tools.as_deref(),
                developer,
            },
        );
        match tokio::time::timeout(PREPARE_LIMIT, preparing).await {
            // The `=` form: these options take any number of values otherwise.
            Ok(Some(session)) => {
                args.insert(0, format!("--mcp-config={}", session.path));
                if !session.allowed.is_empty() {
                    args.insert(0, format!("--allowedTools={}", session.allowed.join(",")));
                }
            }
            Ok(None) => {}
            Err(_) => {
                tracing::warn!(instance = %self.id, "preparing the MCP servers took too long; the session starts without them");
            }
        }
        request
    }
}
