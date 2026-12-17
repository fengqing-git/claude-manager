//! What the app asks about granted sessions (`plugin.grant*`). Only the app's own windows on
//! this computer allow one: not the command line, no plugin, and nobody who was let in.

use cm_model::Language;
use cm_proto::method::{self, Call, Method};
use cm_proto::{ApiError, MAX_PLUGIN_GRANT_LOG, PLUGIN_GRANT_LOG, PluginGrantRecord, PluginGrants};
use serde_json::Value;

use super::state::Now;
use super::{Grants, audit, policy};
use crate::daemon::Daemon;
use crate::remote::handlers::{Caller, app_only};

pub(crate) async fn run(daemon: &Daemon, caller: Caller, call: Call) -> Result<Value, ApiError> {
    // Their requests are stopped before they get here; none of this depends on that alone.
    if !caller.is_local
        && let Some(refusal) = policy::refusal(call.name(), &Value::Null)
    {
        return Err(refusal.error());
    }
    let grants = daemon.plugins.grants();
    match call {
        Call::PluginGrantsGet(()) => reply::<method::PluginGrantsGet>(Ok(grants.views())),
        Call::PluginGrantAnswer(params) => {
            app_only(caller.client, method::PluginGrantAnswer::NAME)?;
            reply::<method::PluginGrantAnswer>(grants.answer(&params.grant, params.allow))
        }
        Call::PluginGrantEndNow(params) => {
            grants.end(&params.grant).await;
            reply::<method::PluginGrantEndNow>(Ok(()))
        }
        Call::PluginGrantLogGet(params) => {
            reply::<method::PluginGrantLogGet>(grants.log(params.limit).await)
        }
        other => Err(ApiError::internal(format!(
            "nothing answers {}",
            other.name()
        ))),
    }
}

impl Grants {
    fn views(&self) -> PluginGrants {
        let language = self
            .ports
            .get()
            .map_or(Language::En, |ports| ports.language());
        self.at(Now::read()).views(language)
    }

    /// The newest records first, the open session's as it stands now.
    pub(super) async fn log(&self, limit: Option<u32>) -> Result<Vec<PluginGrantRecord>, ApiError> {
        let limit = limit.unwrap_or(PLUGIN_GRANT_LOG);
        if !(1..=MAX_PLUGIN_GRANT_LOG).contains(&limit) {
            let error = format!("limit must be 1 to {MAX_PLUGIN_GRANT_LOG}");
            return Err(ApiError::invalid_request(error).with_param("max", MAX_PLUGIN_GRANT_LOG));
        }
        let Some(ports) = self.ports.get() else {
            return Ok(Vec::new());
        };
        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let mut rows = ports.saved(limit).await?;
        if let Some(open) = &self.at(Now::read()).open {
            let now = open.row();
            match rows.iter_mut().find(|row| row.id == now.id) {
                Some(row) => *row = now,
                None => rows.insert(0, now),
            }
            rows.truncate(limit);
        }
        Ok(rows.into_iter().map(audit::record).collect())
    }
}

fn reply<M: Method>(result: Result<M::Output, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(result?)
        .map_err(|error| ApiError::internal(format!("could not write the answer: {error}")))
}
