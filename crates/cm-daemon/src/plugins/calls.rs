//! A plugin's calls, answered: past the gate, then by the daemon's methods as for the app, or
//! by the host's own services.

use std::sync::Arc;

use cm_platform::ProcessIdentity;
use cm_plugin_channel::{ApiError, Call};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::checks::{self, Shared};
use super::errors;
use super::gate::{Cleared, Gate};
use super::host::{Caller, Host};
use super::log::Log;
use super::official::{self, Official};
use super::services::Services;
use super::usage::Usage;

/// What answering one plugin's calls needs, for as long as its process runs.
pub(crate) struct Context {
    pub(crate) gate: Gate,
    pub(crate) host: Arc<dyn Host>,
    pub(crate) caller: Caller,
    pub(crate) log: Arc<Log>,
    /// What developer mode counts of the plugin.
    pub(crate) usage: Arc<Usage>,
    pub(crate) services: Services,
    /// What every plugin of the daemon shares.
    pub(crate) shared: Arc<Shared>,
    pub(crate) official: Arc<Official>,
    /// The plugin's program, when the system could tell.
    pub(crate) process: Option<ProcessIdentity>,
    /// Cancelled as soon as the plugin is to stop.
    pub(crate) stop: CancellationToken,
}

pub(crate) async fn answer(context: &Context, call: &Call) -> Result<Value, ApiError> {
    let refused = |error: &ApiError| context.usage.refused(&call.api, error);
    match context.gate.check_call(call).await.inspect_err(refused)? {
        Cleared::Method {
            exposed,
            params,
            check: None,
        } => context
            .host
            .dispatch(&context.caller, exposed.method, params)
            .await
            .map_err(errors::from_daemon),
        Cleared::Method {
            exposed,
            params,
            check: Some(check),
        } => checks::answer(context, check, exposed.method, params)
            .await
            .inspect_err(refused),
        Cleared::Service { name, params } => context.services.answer(context, name, params).await,
        Cleared::Official { name, params } => official::answer(context, name, params).await,
    }
}
