//! What each account that sees a shared folder may do with it. Every account may change it,
//! unless the folder is read-only for that account.

use cm_model::{FolderId, InstanceId};
use cm_proto::{ApiError, ErrorCode, FolderView, SetFolderReadOnly};
use cm_store::{FolderRecord, Store, StoreError};

use super::publish;
use crate::daemon::Daemon;
use crate::sharing;

/// `folder.setReadOnly`: lets an account that sees the folder change it, or only read it.
pub(crate) async fn set_read_only(
    daemon: &Daemon,
    params: SetFolderReadOnly,
) -> Result<FolderView, ApiError> {
    let SetFolderReadOnly {
        id,
        instance,
        read_only,
    } = params;
    let record = daemon
        .store
        .call(move |store| assign(store, id, instance, read_only))
        .await??;
    tracing::info!(folder = %id, %instance, read_only, "changed what an account may do with a shared folder");
    let view = publish(daemon, record).await;
    sharing::sync(daemon).await;
    view
}

/// Checks and changes the access in one store call, so access can't change in between.
fn assign(
    store: &mut Store,
    id: FolderId,
    instance: InstanceId,
    read_only: bool,
) -> Result<Result<FolderRecord, ApiError>, StoreError> {
    let Some(record) = store.folder(id)? else {
        return Ok(Err(ApiError::not_found("folder", id)));
    };
    let Some(account) = store.instance(instance)? else {
        return Ok(Err(ApiError::not_found("account", instance)));
    };
    if !record.instances.contains(&instance) {
        return Ok(Err(ApiError::new(
            ErrorCode::FolderNotShared,
            "only an account that sees the folder can change it",
        )
        .with_param("path", &record.folder.path)
        .with_param("account", account.slot.command())));
    }
    store.set_folder_read_only(id, instance, read_only)?;
    Ok(store
        .folder(id)?
        .ok_or_else(|| ApiError::not_found("folder", id)))
}
