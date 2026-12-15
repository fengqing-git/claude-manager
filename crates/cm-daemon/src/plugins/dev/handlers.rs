//! The `plugin.dev*` methods, as `dispatch` hands them over. None of them reaches a phone or a
//! plugin (`never` in the method table).

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::method::{self, Call, Method};
use cm_proto::{ApiError, DevLogs};
use serde_json::Value;

use super::DevMode;
use crate::app_store::handlers::unavailable;
use crate::daemon::Daemon;

pub(crate) async fn run(daemon: &Arc<Daemon>, call: Call) -> Result<Value, ApiError> {
    let name = call.name();
    let dev = daemon
        .developer_mode
        .get()
        .cloned()
        .ok_or_else(|| unavailable(name))?;
    match call {
        Call::PluginDevStatus(()) => {
            dev.refresh_if_stale();
            reply::<method::PluginDevStatus>(Ok(dev.status()))
        }
        Call::PluginDevSetEnabled(params) => {
            reply::<method::PluginDevSetEnabled>(dev.set_enabled(params.enabled).await)
        }
        Call::PluginDevBuild(params) => {
            reply::<method::PluginDevBuild>(dev.build_folder(&params.folder).await)
        }
        Call::PluginDevCancel(()) => {
            dev.cancel();
            reply::<method::PluginDevCancel>(Ok(()))
        }
        Call::PluginDevInstall(params) => {
            let accounts = existing(daemon, params.accounts)?;
            reply::<method::PluginDevInstall>(dev.install(&params.package, accounts).await)
        }
        Call::PluginDevReload(params) => {
            reply::<method::PluginDevReload>(dev.reload(&params.plugin).await)
        }
        Call::PluginDevSetAutoReload(params) => reply::<method::PluginDevSetAutoReload>(
            dev.set_auto_reload(&params.plugin, params.enabled).await,
        ),
        Call::PluginDevRemove(params) => {
            let removed = dev.remove(&params.plugin, params.delete_data).await;
            if removed.is_ok() && params.delete_data {
                daemon.plugins.forget(&params.plugin);
            }
            reply::<method::PluginDevRemove>(removed)
        }
        Call::PluginDevLogs(params) => {
            installed(&dev, daemon, &params.plugin)?;
            let logs = daemon
                .plugins
                .dev_logs(&params.plugin, params.after)
                .unwrap_or(DevLogs {
                    lines: Vec::new(),
                    last: 0,
                    skipped: false,
                });
            reply::<method::PluginDevLogs>(Ok(logs))
        }
        Call::PluginDevUsage(params) => {
            installed(&dev, daemon, &params.plugin)?;
            let usage = daemon
                .plugins
                .usage(&params.plugin)
                .ok_or_else(|| ApiError::not_found("plugin", &params.plugin));
            reply::<method::PluginDevUsage>(usage)
        }
        other => Err(unavailable(other.name())),
    }
}

/// Developer mode is on and `plugin` is installed, from the store or a folder.
fn installed(dev: &DevMode, daemon: &Daemon, plugin: &str) -> Result<(), ApiError> {
    dev.check_on()?;
    let is_installed = daemon
        .plugin_installs
        .get()
        .is_some_and(|installer| installer.is_installed(plugin));
    if is_installed {
        Ok(())
    } else {
        Err(ApiError::not_found("plugin", plugin))
    }
}

/// `accounts`, when every one of them exists.
fn existing(daemon: &Daemon, accounts: Vec<InstanceId>) -> Result<Vec<InstanceId>, ApiError> {
    match accounts
        .iter()
        .find(|account| daemon.instances.get(**account).is_none())
    {
        Some(missing) => Err(ApiError::not_found("account", missing)),
        None => Ok(accounts),
    }
}

fn reply<M: Method>(result: Result<M::Output, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(result?)
        .map_err(|error| ApiError::internal(format!("could not write the answer: {error}")))
}
