//! The one place the guard learns who can write where: the shared folders accounts may
//! change, and which of those accounts are running.

use std::collections::BTreeMap;
use std::path::PathBuf;

use cm_gitguard::GuardedFolder;
use cm_model::InstanceId;
use cm_proto::ApiError;

use crate::daemon::Daemon;
use crate::sharing;

/// The folders to guard, and each account's command mapped back to the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Writers {
    pub(crate) folders: Vec<GuardedFolder>,
    pub(crate) accounts: BTreeMap<String, InstanceId>,
}

/// Every folder some account may change, with the commands of those accounts that are running
/// (starting, running, or stopping: their Linux may still write).
pub(crate) async fn guarded_folders(daemon: &Daemon) -> Result<Writers, ApiError> {
    let writable = sharing::writable_folders(daemon).await?;
    let instances = daemon.store.call(|store| store.list_instances()).await?;
    let commands: BTreeMap<InstanceId, String> = instances
        .iter()
        .map(|instance| (instance.id, instance.slot.command()))
        .collect();
    let folders = writable
        .into_iter()
        .map(|folder| {
            let writers = folder
                .writers
                .iter()
                .filter(|writer| {
                    daemon
                        .instances
                        .get(**writer)
                        .is_some_and(|handle| handle.status().state.is_active())
                })
                .filter_map(|writer| commands.get(writer).cloned())
                .collect();
            GuardedFolder {
                path: PathBuf::from(folder.path),
                writers,
            }
        })
        .collect();
    let accounts = commands
        .into_iter()
        .map(|(id, command)| (command, id))
        .collect();
    Ok(Writers { folders, accounts })
}
