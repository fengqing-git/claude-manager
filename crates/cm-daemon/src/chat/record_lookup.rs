//! Finding one conversation in the records this computer reads, for taking it up again
//! (`take_up.rs`): which accounts see it, and where its record says it ran; and an account's
//! folders of records here, which the list reads as well (`archive.rs`).

use std::path::PathBuf;
use std::sync::Arc;

use cm_conversations::history::ListSource;
use cm_conversations::{HEAD_SCAN, Judge};
use cm_proto::chat::InstanceId;
use cm_proto::{ApiError, InstanceState};

use super::archive::{folders, model_id};
use super::owners::{Sharing, has_record};
use crate::daemon::Daemon;

/// Where a record says its conversation ran, as this computer names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecordPlace {
    /// The folder it started in.
    pub(crate) cwd: String,
    /// The project it is listed under: the repository of a worktree it started in.
    pub(crate) project: String,
    /// The worktree it started in, by name.
    pub(crate) worktree: Option<String>,
}

/// One account's records on this computer (none when they are only in its Linux, which is not
/// asked), whether its Linux runs, and whether they are read here.
pub(super) async fn here(
    daemon: &Daemon,
    id: cm_model::InstanceId,
) -> Result<(ListSource, bool, bool), ApiError> {
    let instance = crate::resolve::instance(daemon, &id.to_string()).await?;
    let rules = crate::sharing::conversation_rules(daemon, &instance).await?;
    let account = daemon.instances.get(id).and_then(|handle| {
        let is_running =
            handle.with_status(|status| matches!(status.state, InstanceState::Running));
        is_running.then(|| handle.account().cloned()).flatten()
    });
    let is_running = account.is_some();
    let mount = account
        .as_ref()
        .and_then(crate::runtime::Account::conversation_mount);
    let is_sync_wanted =
        daemon.preferences.borrow().conversation_sync && instance.sync_host_sessions;
    let is_here = match mount {
        Some(cm_instance::ConversationMount::Mounted(_)) => true,
        Some(_) => false,
        None => is_sync_wanted,
    };
    let mut list = ListSource {
        instance: InstanceId::from(id.as_uuid()),
        folders: Vec::new(),
        rules: rules.clone(),
        linux_only: Vec::new(),
    };
    if is_here {
        let library = daemon.mcp.home().join(".claude").join("projects");
        let private = daemon.paths.instance_dir(id).join("conversations");
        list.folders = tokio::task::spawn_blocking(move || folders(&library, &private, &rules))
            .await
            .map_err(|error| {
                crate::errors::internal("reading the conversations stopped", &error)
            })?;
    }
    Ok((list, is_running, is_here))
}

/// Whether `id`'s records on this computer hold `session`: its Claude Code can take the
/// conversation up there. False when they are only in its Linux, or cannot be read.
pub(crate) async fn has_record_here(
    daemon: &Daemon,
    id: cm_model::InstanceId,
    session: &str,
) -> bool {
    let Ok((list, _, is_here)) = here(daemon, id).await else {
        return false;
    };
    if !is_here {
        return false;
    }
    let named = session.to_owned();
    tokio::task::spawn_blocking(move || {
        list.folders.iter().any(|folder| has_record(folder, &named))
    })
    .await
    .unwrap_or(false)
}

/// The accounts whose records on this computer hold `session`, oldest first, the one whose
/// origin log says it started it when several do, and those whose Linux runs.
pub(super) async fn sharing(daemon: &Arc<Daemon>, session: &str) -> Result<Sharing, ApiError> {
    let mut accounts = Vec::new();
    let mut up = Vec::new();
    for (id, _) in daemon.instances.all_with_ids() {
        let (list, is_running, _) = here(daemon, id).await?;
        let named = session.to_owned();
        let is_seen = tokio::task::spawn_blocking(move || {
            list.folders.iter().any(|folder| has_record(folder, &named))
        })
        .await
        .map_err(|error| crate::errors::internal("finding a conversation stopped", &error))?;
        if is_seen {
            let account = InstanceId::from(id.as_uuid());
            accounts.push(account);
            if is_running {
                up.push(account);
            }
        }
    }
    accounts.sort_unstable();
    let started_by = if accounts.len() > 1 {
        let logs: Vec<(cm_model::InstanceId, PathBuf)> = accounts
            .iter()
            .map(|account| {
                let id = model_id(*account);
                (
                    id,
                    daemon
                        .paths
                        .instance_dir(id)
                        .join("conversation-origins.jsonl"),
                )
            })
            .collect();
        let reader = Arc::clone(daemon);
        let named = session.to_owned();
        tokio::task::spawn_blocking(move || {
            reader
                .conversation_index
                .started(&logs)
                .get(&named)
                .copied()
        })
        .await
        .map_err(|error| crate::errors::internal("reading where it started stopped", &error))?
        .map(|id| InstanceId::from(id.as_uuid()))
    } else {
        None
    };
    Ok(Sharing {
        accounts,
        started_by,
        up,
    })
}

/// Where `instance`'s record of `session` says it ran, as this computer names it.
pub(super) async fn record_place(
    daemon: &Daemon,
    instance: cm_model::InstanceId,
    session: &str,
) -> Result<Option<RecordPlace>, ApiError> {
    let (list, _, _) = here(daemon, instance).await?;
    let session = session.to_owned();
    tokio::task::spawn_blocking(move || place_of(&list, &session))
        .await
        .map_err(|error| crate::errors::internal("reading a record stopped", &error))
}

/// Where the record of `session` in one of `list`'s folders says it ran. Blocking.
fn place_of(list: &ListSource, session: &str) -> Option<RecordPlace> {
    let folder = list
        .folders
        .iter()
        .find(|folder| has_record(folder, session))?;
    let file = cm_platform::open_without_links(&folder.join(format!("{session}.jsonl"))).ok()?;
    let cwd = cm_conversations::transcript_cwd(file, HEAD_SCAN)?;
    let cwd = Judge::new(&list.rules).listed(folder, cwd);
    let place = list.rules.place(&cwd);
    Some(RecordPlace {
        cwd: place.cwd,
        project: place.project,
        worktree: place.worktree,
    })
}
