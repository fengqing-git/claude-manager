mod containment;
mod lookup;
mod plan;
mod read_only;
mod workspace;

use std::collections::BTreeMap;
use std::path::Path;

use cm_model::{Folder, FolderId, InstanceId, MAX_FOLDERS};
use cm_platform::{FolderInfo, FolderRuleViolation, inspect_folder};
use cm_proto::{
    AddFolder, ApiError, ErrorCode, Event, FolderTarget, FolderView, Removed, SetFolderAccess,
};
use cm_store::{FolderRecord, Store, StoreError};
use jiff::Timestamp;

pub(crate) use self::containment::is_inside;
pub(crate) use self::lookup::{check, require_shared};
use self::plan::{Plan, merged_access, merged_read_only, plan};
pub(crate) use self::read_only::set_read_only;
pub(crate) use self::workspace::workspace;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::views;
use crate::{resolve, sharing};

/// Longest path a client may send.
const MAX_PATH_LEN: usize = 1024;
/// Most accounts one request may name.
const MAX_ACCOUNTS: usize = 256;

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<FolderView>, ApiError> {
    let records = daemon.store.call(|store| store.list_folders()).await?;
    views::folder_views(daemon, records).await
}

/// What sharing a folder changed.
struct Shared {
    id: FolderId,
    /// Folders inside it that it replaced.
    replaced: Vec<FolderId>,
    is_changed: bool,
}

/// Shares a folder with more accounts, registering it first if needed. Shared folders never
/// overlap: a folder inside a shared one is answered with that folder, and a folder around
/// shared ones replaces them only with `replace`. Adding a folder again accepts whatever is
/// now at its path. Accounts that get the folder here may change it; accounts that see it
/// already keep what they may do.
pub(crate) async fn add(daemon: &Daemon, params: AddFolder) -> Result<FolderView, ApiError> {
    check_account_count(params.instances.len())?;
    let instances = resolve::instances(daemon, &params.instances).await?;
    let info = inspect(&params.path).await?;
    check_rules(daemon, &info.path)?;
    let commands_of: BTreeMap<InstanceId, String> = instances
        .iter()
        .map(|instance| (instance.id, instance.slot.command()))
        .collect();
    let replace = params.replace;
    // Planning and changing happen in one store call, so concurrent requests can't overlap.
    let shared = daemon
        .store
        .call(move |store| share(store, info, &commands_of, replace))
        .await??;
    for id in &shared.replaced {
        daemon
            .events
            .publish(Event::FolderRemoved(Removed { id: *id }));
    }
    let id = shared.id;
    let record = daemon
        .store
        .call(move |store| store.folder(id))
        .await?
        .ok_or_else(|| ApiError::internal("a folder vanished while being shared"))?;
    if shared.is_changed {
        let view = publish(daemon, record).await;
        sharing::sync(daemon).await;
        view
    } else {
        views::folder_view_of(daemon, record).await
    }
}

fn share(
    store: &mut Store,
    info: FolderInfo,
    commands_of: &BTreeMap<InstanceId, String>,
    replace: bool,
) -> Result<Result<Shared, ApiError>, StoreError> {
    let ids: Vec<InstanceId> = commands_of.keys().copied().collect();
    let records = store.list_folders()?;
    let now = Timestamp::now();
    let folder_path = |id: FolderId| {
        records
            .iter()
            .find(|record| record.folder.id == id)
            .map_or_else(String::new, |record| record.folder.path.clone())
    };
    let shared = match plan(&records, &info.path, &ids) {
        Plan::Existing(id) => {
            let existing = records.iter().find(|record| record.folder.id == id);
            if existing.is_some_and(|record| record.folder.identity != info.identity) {
                store.update_folder_identity(id, info.identity)?;
            }
            store.grant_folder_access(id, &ids, now)?;
            Shared {
                id,
                replaced: Vec::new(),
                is_changed: true,
            }
        }
        Plan::Covered(id) => Shared {
            id,
            replaced: Vec::new(),
            is_changed: false,
        },
        Plan::CoveredWithout { folder, missing } => {
            let accounts: Vec<&str> = missing
                .iter()
                .filter_map(|id| commands_of.get(id).map(String::as_str))
                .collect();
            return Ok(Err(inside_shared(
                &info.path,
                &folder_path(folder),
                &accounts.join(", "),
            )));
        }
        Plan::Replaces(children) if !replace => {
            let paths: Vec<String> = children.iter().map(|id| folder_path(*id)).collect();
            return Ok(Err(contains_shared(&info.path, &paths)));
        }
        Plan::Replaces(children) => {
            if records.len() - children.len() >= MAX_FOLDERS {
                return Ok(Err(too_many_folders()));
            }
            let folder = new_folder(info, now);
            let access = merged_access(&records, &children, &ids);
            let read_only = merged_read_only(&records, &children);
            store.replace_folders(&folder, &access, &children, &read_only)?;
            Shared {
                id: folder.id,
                replaced: children,
                is_changed: true,
            }
        }
        Plan::New => {
            if records.len() >= MAX_FOLDERS {
                return Ok(Err(too_many_folders()));
            }
            let folder = new_folder(info, now);
            store.create_folder(&folder, &ids, &[])?;
            Shared {
                id: folder.id,
                replaced: Vec::new(),
                is_changed: true,
            }
        }
    };
    Ok(Ok(shared))
}

fn new_folder(info: FolderInfo, now: Timestamp) -> Folder {
    Folder {
        id: FolderId::generate(),
        path: info.path,
        identity: info.identity,
        created_at: now,
    }
}

/// Lets `account` see a folder that is shared already, and change it: at once while its Linux
/// runs, else from its next start.
pub(crate) async fn give(
    daemon: &Daemon,
    record: FolderRecord,
    account: InstanceId,
) -> Result<FolderView, ApiError> {
    let id = record.folder.id;
    sharing::shareable(daemon, record)
        .await
        .map_err(|why| ApiError::invalid_request(why).with_param("reason", "not_shareable"))?;
    let record = daemon
        .store
        .call(move |store| {
            store.grant_folder_access(id, &[account], Timestamp::now())?;
            store.set_folder_read_only(id, account, false)?;
            store.folder(id)
        })
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    tracing::info!(folder = %id, instance = %account, "the person gave an account a shared folder");
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

pub(crate) async fn set_access(
    daemon: &Daemon,
    params: SetFolderAccess,
) -> Result<FolderView, ApiError> {
    check_account_count(params.instances.len())?;
    let id = params.id;
    let ids = params.instances;
    let record = daemon
        .store
        .call(move |store| {
            for instance in &ids {
                if store.instance(*instance)?.is_none() {
                    return Ok(Err(ApiError::not_found("account", instance)));
                }
            }
            store.set_folder_access(id, &ids, Timestamp::now())?;
            Ok(store
                .folder(id)?
                .ok_or_else(|| ApiError::not_found("folder", id)))
        })
        .await??;
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

pub(crate) async fn remove(daemon: &Daemon, params: FolderTarget) -> Result<(), ApiError> {
    let id = params.id;
    daemon
        .store
        .call(move |store| store.delete_folder(id))
        .await?;
    daemon.events.publish(Event::FolderRemoved(Removed { id }));
    sharing::sync(daemon).await;
    Ok(())
}

/// Shares a changed folder again, as long as its path still leads to the same place.
pub(crate) async fn refresh(daemon: &Daemon, params: FolderTarget) -> Result<FolderView, ApiError> {
    let id = params.id;
    let record = daemon
        .store
        .call(move |store| store.folder(id))
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    let info = inspect(&record.folder.path).await?;
    if info.path != record.folder.path {
        return Err(folder_changed(&record.folder.path));
    }
    check_rules(daemon, &info.path)?;
    let record = daemon
        .store
        .call(move |store| {
            store.update_folder_identity(id, info.identity)?;
            store.folder(id)
        })
        .await?
        .ok_or_else(|| ApiError::not_found("folder", id))?;
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

pub(super) async fn inspect(path: &str) -> Result<FolderInfo, ApiError> {
    if path.len() > MAX_PATH_LEN || !Path::new(path).is_absolute() {
        return Err(
            ApiError::invalid_request("folders must be given as absolute paths")
                .with_param("path", path.chars().take(MAX_PATH_LEN).collect::<String>()),
        );
    }
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || inspect_folder(Path::new(&path)))
        .await
        .map_err(api)?
        .map_err(api)
}

fn check_rules(daemon: &Daemon, path: &str) -> Result<(), ApiError> {
    daemon
        .folder_rules()
        .check(path)
        .map_err(|violation| forbidden(path, &violation))
}

fn forbidden(path: &str, violation: &FolderRuleViolation) -> ApiError {
    #[cfg(unix)]
    if let FolderRuleViolation::CoversLinux(linux) = violation {
        return ApiError::new(ErrorCode::FolderReplacesLinux, violation.to_string())
            .with_param("path", path)
            .with_param("linux_path", linux);
    }
    ApiError::new(ErrorCode::FolderForbidden, violation.to_string()).with_param("path", path)
}

fn check_account_count(count: usize) -> Result<(), ApiError> {
    if count > MAX_ACCOUNTS {
        return Err(ApiError::invalid_request(
            "too many accounts in one request",
        ));
    }
    Ok(())
}

pub(crate) fn too_many_folders() -> ApiError {
    ApiError::new(
        ErrorCode::TooManyFolders,
        "the shared folder limit is reached",
    )
    .with_param("limit", MAX_FOLDERS)
}

fn inside_shared(path: &str, folder: &str, accounts: &str) -> ApiError {
    ApiError::new(
        ErrorCode::FolderInsideShared,
        "the folder lies inside a shared folder that some of the accounts can't see",
    )
    .with_param("path", path)
    .with_param("folder", folder)
    .with_param("accounts", accounts)
}

fn contains_shared(path: &str, folders: &[String]) -> ApiError {
    ApiError::new(
        ErrorCode::FolderContainsShared,
        "sharing the folder would replace the shared folders inside it",
    )
    .with_param("path", path)
    .with_param("folders", folders.join(", "))
    .with_param("count", folders.len())
}

fn folder_changed(path: &str) -> ApiError {
    ApiError::new(ErrorCode::FolderChanged, "the folder was replaced").with_param("path", path)
}

pub(super) async fn publish(daemon: &Daemon, record: FolderRecord) -> Result<FolderView, ApiError> {
    let view = views::folder_view_of(daemon, record).await?;
    daemon.events.publish(Event::FolderChanged(view.clone()));
    Ok(view)
}
