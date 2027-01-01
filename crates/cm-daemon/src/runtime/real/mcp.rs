//! Each running account's MCP hub (`docs/mcp.md`): started when Linux is ready, started again
//! after a pause if it ends while Linux runs, and every connection it carried ended when Linux
//! stops. The hub and its connections never count as activity.

use std::sync::{Arc, Weak};

use cm_instance::{
    AgyTools, InstanceState, MCP_ACCOUNT, MCP_BRIDGE, MCP_FILES, MCP_REGISTRATION, SessionCommand,
};
use cm_model::SessionId;
use cm_proto::ApiError;
use futures::future::BoxFuture;
use serde_json::{Map, Value};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::RealAccount;
use crate::errors::Chain;
use crate::mcp::session::{NoTools, tools_late};
use crate::mcp::{self, GuestPipe, GuestProcess, Launcher, SessionTools, agy, codex};

/// Starts bridge programs in the account's Linux, as long as the account exists.
struct AccountLauncher(Weak<RealAccount>);

impl Launcher for AccountLauncher {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        let account = self.0.clone();
        Box::pin(async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let label = match argv.first().map(String::as_str) {
                Some(MCP_REGISTRATION | MCP_FILES) => "registration",
                Some(MCP_ACCOUNT) => "scan",
                _ if argv.get(1).map(String::as_str) == Some("attach") => "attach",
                _ => "write-config",
            };
            let opened = match label {
                "attach" => account.runtime.open_mcp_connection(argv).await,
                _ => account.runtime.open_service(argv).await,
            };
            let handle = opened.map_err(|error| Chain(&error).to_string())?;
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
            () = keep_codex(account.clone()) => false,
            () = keep_agy(account.clone()) => false,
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

/// Has the account's hub running; returns only when the account is gone.
async fn run_hubs(account: Weak<RealAccount>, connections: CancellationToken) {
    let Some(current) = account.upgrade() else {
        return;
    };
    let (host, bridge) = (Arc::clone(&current.services.mcp), Arc::clone(&current.mcp));
    drop(current);
    let launcher: Arc<dyn Launcher> = Arc::new(AccountLauncher(account.clone()));
    let open = || {
        let account = account.clone();
        async move {
            let account = account.upgrade()?;
            let argv = vec![MCP_BRIDGE.to_owned(), "hub".to_owned()];
            let opened = account.runtime.open_service(argv).await;
            Some(
                opened
                    .map(|handle| mcp::from_session(handle, "hub"))
                    .map_err(|error| Chain(&error).to_string()),
            )
        }
    };
    mcp::keep_hub(&bridge, &host, &launcher, &connections, open).await;
}

/// Keeps the account's servers in the settings of its Codex; returns only when the account is
/// gone.
async fn keep_codex(account: Weak<RealAccount>) {
    let Some(current) = account.upgrade() else {
        return;
    };
    let (host, bridge) = (Arc::clone(&current.services.mcp), Arc::clone(&current.mcp));
    let install = current.codex_install();
    drop(current);
    let write = |servers: Map<String, Value>| {
        let account = account.clone();
        async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let written = account.runtime.set_codex_servers(&servers).await;
            written.map_err(|error| Chain(&error).to_string())
        }
    };
    codex::account::keep(&host, &bridge, install, write).await;
}

/// Keeps our own plugin of its agy, with the account's servers; returns only when the account is
/// gone.
async fn keep_agy(account: Weak<RealAccount>) {
    let Some(current) = account.upgrade() else {
        return;
    };
    let (host, bridge) = (Arc::clone(&current.services.mcp), Arc::clone(&current.mcp));
    let install = current.runtime.agy();
    drop(current);
    let write = |tools: AgyTools| {
        let account = account.clone();
        async move {
            let account = account.upgrade().ok_or("the account is gone")?;
            let written = account.runtime.set_agy_tools(tools).await;
            written.map_err(|error| Chain(&error).to_string())
        }
    };
    agy::account::keep(&host, &bridge, install, write).await;
}

impl RealAccount {
    /// Gives `claude` this computer's MCP servers for where it works, with `--mcp-config`;
    /// `false` when they did not get ready in time. One of the crew's own sessions is not
    /// opened then.
    pub(super) async fn with_mcp(
        self: &Arc<Self>,
        mut request: cm_instance::SessionRequest,
        session: SessionId,
        task_tools: Option<String>,
        lead_tools: Option<String>,
    ) -> Result<(cm_instance::SessionRequest, bool), ApiError> {
        let SessionCommand::Claude(args) = &mut request.command else {
            return Ok((request, true));
        };
        let tools = SessionTools {
            task: task_tools.as_deref(),
            lead: lead_tools.as_deref(),
            developer: crate::mcp::builtin_developer::is_mounted(args),
        };
        let launcher = AccountLauncher(Arc::downgrade(self));
        let prepared = self
            .services
            .mcp
            .prepare_session(&self.mcp, &launcher, session, &request.cwd, tools)
            .await;
        match prepared {
            // The `=` form: these options take any number of values otherwise.
            Ok(Some(session)) => {
                args.insert(0, format!("--mcp-config={}", session.path));
                if !session.allowed.is_empty() {
                    args.insert(0, format!("--allowedTools={}", session.allowed.join(",")));
                }
            }
            Ok(None) => {}
            Err(NoTools) if tools.is_crews() => return Err(tools_late()),
            Err(NoTools) => return Ok((request, false)),
        }
        Ok((request, true))
    }
}
