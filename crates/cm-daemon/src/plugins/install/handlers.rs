//! The `plugin.*` methods installing and updating answers, as `dispatch` hands them over.

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, InstallPlugin, InstalledPlugins, MAX_PLUGIN_FOLDERS, PluginImage, PluginLogLine,
    PluginLogsQuery, PluginSlug, PluginTarget, PluginUiFile, PluginUiFileQuery, SetPluginAccounts,
    SetPluginAutoUpdate, SetPluginEnabled, SetPluginFolders,
};

use super::Installer;
use crate::app_store::handlers::unavailable;
use crate::daemon::Daemon;

async fn installer(daemon: &Daemon, method: &str) -> Result<Arc<Installer>, ApiError> {
    let installer = daemon
        .plugin_installs
        .get()
        .cloned()
        .ok_or_else(|| unavailable(method))?;
    installer.wait_ready().await;
    Ok(installer)
}

pub(crate) async fn list(daemon: &Daemon) -> Result<InstalledPlugins, ApiError> {
    Ok(installer(daemon, "plugin.list").await?.view())
}

pub(crate) async fn install(daemon: &Daemon, params: InstallPlugin) -> Result<(), ApiError> {
    let accounts = existing(daemon, params.accounts)?;
    let folders = shared_folders(daemon, params.folders).await?;
    installer(daemon, "plugin.install")
        .await?
        .install_with(&params.slug, &params.package, accounts, folders)
        .await
}

pub(crate) async fn cancel(daemon: &Daemon, params: PluginSlug) -> Result<(), ApiError> {
    installer(daemon, "plugin.cancel")
        .await?
        .cancel(&params.slug);
    Ok(())
}

pub(crate) async fn uninstall(daemon: &Daemon, params: PluginTarget) -> Result<(), ApiError> {
    installer(daemon, "plugin.uninstall")
        .await?
        .uninstall(&params.plugin)
        .await
}

pub(crate) async fn restore(daemon: &Daemon, params: PluginTarget) -> Result<(), ApiError> {
    installer(daemon, "plugin.restore")
        .await?
        .restore(&params.plugin, |account| {
            daemon.instances.get(account).is_some()
        })
        .await
}

pub(crate) async fn set_enabled(daemon: &Daemon, params: SetPluginEnabled) -> Result<(), ApiError> {
    installer(daemon, "plugin.setEnabled")
        .await?
        .set_enabled(&params.plugin, params.enabled)
        .await
}

pub(crate) async fn check_updates(daemon: &Daemon) -> Result<InstalledPlugins, ApiError> {
    let installer = installer(daemon, "plugin.checkUpdates").await?;
    let found = installer.check_updates().await;
    if !found.is_empty() && installer.read(|state| state.auto_update) {
        let updating = Arc::clone(&installer);
        tokio::spawn(async move { updating.update_all().await });
    }
    Ok(installer.view())
}

pub(crate) async fn update(daemon: &Daemon, params: PluginTarget) -> Result<(), ApiError> {
    installer(daemon, "plugin.update")
        .await?
        .update(&params.plugin)
        .await
}

pub(crate) async fn set_auto_update(
    daemon: &Daemon,
    params: SetPluginAutoUpdate,
) -> Result<(), ApiError> {
    installer(daemon, "plugin.setAutoUpdate")
        .await?
        .set_auto_update(params.enabled)
        .await
}

pub(crate) async fn set_accounts(
    daemon: &Daemon,
    params: SetPluginAccounts,
) -> Result<(), ApiError> {
    let accounts = existing(daemon, params.accounts)?;
    installer(daemon, "plugin.setAccounts")
        .await?
        .set_accounts(&params.plugin, accounts)
        .await
}

/// `plugin.setFolders`: its conversations in a folder no longer picked stop at once.
pub(crate) async fn set_folders(daemon: &Daemon, params: SetPluginFolders) -> Result<(), ApiError> {
    let folders = shared_folders(daemon, params.folders).await?;
    installer(daemon, "plugin.setFolders")
        .await?
        .set_folders(&params.plugin, folders.clone())
        .await?;
    daemon
        .chat
        .stop_plugin_outside(&params.plugin, &folders)
        .await;
    Ok(())
}

/// The folders `plugin` picked for its conversations; none while plugins are not set up.
pub(crate) fn folders_of(daemon: &Daemon, plugin: &str) -> Vec<String> {
    daemon
        .plugin_installs
        .get()
        .map(|installer| installer.folders_of(plugin))
        .unwrap_or_default()
}

/// `folders`, once each, if every one is a folder shared with an account.
async fn shared_folders(daemon: &Daemon, folders: Vec<String>) -> Result<Vec<String>, ApiError> {
    if folders.len() > MAX_PLUGIN_FOLDERS {
        return Err(
            ApiError::invalid_request(format!("at most {MAX_PLUGIN_FOLDERS} folders"))
                .with_param("field", "folders"),
        );
    }
    if folders.is_empty() {
        return Ok(folders);
    }
    let records = daemon.store.call(|store| store.list_folders()).await?;
    let mut picked: Vec<String> = Vec::new();
    for folder in folders {
        let is_shared = records
            .iter()
            .any(|record| record.folder.path == folder && !record.instances.is_empty());
        if !is_shared {
            return Err(ApiError::new(
                cm_proto::ErrorCode::FolderNotShared,
                "the folder is not shared with any account",
            )
            .with_param("path", &folder));
        }
        if !picked.contains(&folder) {
            picked.push(folder);
        }
    }
    Ok(picked)
}

pub(crate) async fn logs(
    daemon: &Daemon,
    params: PluginLogsQuery,
) -> Result<Vec<PluginLogLine>, ApiError> {
    installer(daemon, "plugin.logs")
        .await?
        .logs(&params.plugin, params.lines)
}

pub(crate) async fn icon(daemon: &Daemon, params: PluginTarget) -> Result<PluginImage, ApiError> {
    installer(daemon, "plugin.icon")
        .await?
        .icon(&params.plugin)
        .await
}

pub(crate) async fn ui_file(
    daemon: &Daemon,
    params: PluginUiFileQuery,
) -> Result<PluginUiFile, ApiError> {
    installer(daemon, "plugin.uiFile")
        .await?
        .ui_file(&params.slug, &params.path)
        .await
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
