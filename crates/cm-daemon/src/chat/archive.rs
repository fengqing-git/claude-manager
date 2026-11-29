//! Where the records of conversations are, for the list's `recent` and for reading a
//! conversation that is not live (stage2.md, 列表與歷史). An account's records are read on this
//! computer while its conversation view is mounted, or would be at its next start; otherwise
//! they are only in its Linux, and the list says so.
//!
//! On this computer the folders are the account's own and the library's project folders its
//! view shows, a library folder only when the conversations sampled in it started inside the
//! shared folder it would belong to, as the conversation list decides (`conversations/index`;
//! the same rules, read here for the chat service). Listed for every account, a library folder
//! several of them see is read once, and what is in it says which accounts see it
//! (`owners.rs`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use cm_conversations::history::{LinuxOnly, ListSource, Storage};
use cm_conversations::{HEAD_SCAN, Rules};
use cm_proto::chat::{ChatListEntry, ChatRef, InstanceId};
use cm_proto::{ApiError, InstanceState, InstanceTarget};

use super::owners::{Sharing, share_out, sharers};
pub(crate) use super::record_lookup::RecordPlace;
use super::record_lookup::here;
use crate::daemon::Daemon;

const MAX_FOLDERS: usize = 10_000;
/// Records sampled to tell whether a library folder belongs to a shared folder.
const SAMPLED: usize = 3;
const LIST_BUDGET: Duration = Duration::from_secs(5);
/// How long an account's Linux may take to say what it has open.
const OPEN_WAIT: Duration = Duration::from_millis(1500);

/// A page of recent conversations.
#[derive(Debug, Default)]
pub(crate) struct RecentPage {
    pub(crate) recent: Vec<ChatListEntry>,
    pub(crate) cursor: Option<String>,
    /// The accounts that see each listed conversation of a folder several accounts read, by
    /// session; listed under one of them, which the service decides.
    pub(crate) shared: HashMap<String, Sharing>,
}

/// Where a conversation's record is.
pub(crate) enum Location {
    Here(Storage),
    /// Only in the account's Linux.
    Linux {
        is_running: bool,
    },
    Nowhere,
}

#[async_trait]
pub(crate) trait Archive: Send + Sync {
    async fn recent(
        &self,
        instance: Option<InstanceId>,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<RecentPage, ApiError>;
    async fn locate(&self, chat: &ChatRef) -> Result<Location, ApiError>;
    /// Where a conversation of `instance`'s may start for `folder`: a folder shared with it, as
    /// `chatHost.create` checks; the canonical path.
    async fn start_folder(
        &self,
        instance: cm_model::InstanceId,
        folder: &str,
    ) -> Result<String, ApiError>;
    /// The accounts whose records on this computer hold `session`, oldest first, with whatever
    /// tells them apart (`owners.rs`); none when it is in no record here.
    async fn sharing(&self, session: &str) -> Result<Sharing, ApiError>;
    /// Where `instance`'s record of `session` says it ran, as this computer names it; none
    /// when the account has no such record here, or it says nothing of a folder.
    async fn record_place(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<Option<RecordPlace>, ApiError>;
    /// The account whose background review (Claude Manager's own) writes to `session` now.
    fn reviewing(&self, session: &str) -> Option<cm_model::InstanceId>;
    /// Whether a Claude Code in `instance`'s Linux has `session` open, as its registrations
    /// say; false while its Linux is stopped, an error when it could not say in time.
    async fn is_open_in(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<bool, ApiError>;
}

/// The daemon's accounts and their records.
#[derive(Default)]
pub(crate) struct DaemonArchive {
    daemon: OnceLock<Weak<Daemon>>,
}

impl DaemonArchive {
    pub(crate) fn bind(&self, daemon: Weak<Daemon>) {
        let _ = self.daemon.set(daemon);
    }

    pub(crate) fn has_account(&self, id: cm_model::InstanceId) -> bool {
        self.daemon()
            .is_ok_and(|daemon| daemon.instances.get(id).is_some())
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }
}

pub(super) fn model_id(instance: InstanceId) -> cm_model::InstanceId {
    cm_model::InstanceId::from(instance.as_uuid())
}

/// One account's records, and whether its Linux runs.
async fn source(daemon: &Daemon, id: cm_model::InstanceId) -> Result<(ListSource, bool), ApiError> {
    let (mut list, is_running, is_here) = here(daemon, id).await?;
    if !is_here {
        let target = InstanceTarget {
            instance: id.to_string(),
        };
        let index = crate::conversations::index(daemon, target).await?;
        list.linux_only = index
            .conversations
            .into_iter()
            .map(|found| LinuxOnly {
                title: found.title.or(found.prompt).unwrap_or_default(),
                session: found.session,
                project: found.project,
                worktree: found.worktree,
                updated_at: found.updated_at,
                is_headless: found.is_headless,
            })
            .collect();
    }
    Ok((list, is_running))
}

fn subfolders(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .take(MAX_FOLDERS)
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .collect()
}

/// The account's own project folders, and the library's its view shows. Blocking.
pub(super) fn folders(library: &Path, private: &Path, rules: &Rules) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = subfolders(private)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    for (name, path) in subfolders(library) {
        let Some((_, folder)) = rules.shown_name(&name) else {
            continue;
        };
        if belongs(&path, rules, folder) {
            found.push(path);
        }
    }
    found
}

fn belongs(project: &Path, rules: &Rules, folder: usize) -> bool {
    let Ok(entries) = std::fs::read_dir(project) else {
        return false;
    };
    entries
        .take(MAX_FOLDERS)
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.ends_with(".jsonl"))
        })
        .take(SAMPLED)
        .all(|entry| {
            let Ok(file) = cm_platform::open_without_links(&entry.path()) else {
                return true;
            };
            cm_conversations::transcript_cwd(file, HEAD_SCAN)
                .is_none_or(|cwd| rules.belongs(folder, &cwd))
        })
}

pub(crate) fn from_history(error: &cm_conversations::history::HistoryError) -> ApiError {
    use cm_conversations::history::HistoryError;
    match error {
        HistoryError::BadCursor | HistoryError::BadLimit | HistoryError::BadOffset => {
            ApiError::invalid_request(error.to_string())
        }
        HistoryError::NoItem | HistoryError::NoImage => ApiError::not_found("item", "?"),
        // The item is there; the whole of its text is in no record read here.
        HistoryError::NoText => {
            ApiError::not_found("text", "?").with_param("reason", "notInRecord")
        }
        _ => ApiError::internal(error.to_string()),
    }
}

#[async_trait]
impl Archive for DaemonArchive {
    async fn recent(
        &self,
        instance: Option<InstanceId>,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        let daemon = self.daemon()?;
        let ids: Vec<cm_model::InstanceId> = match instance {
            Some(instance) => vec![model_id(instance)],
            None => daemon
                .instances
                .all_with_ids()
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        };
        let is_every_account = instance.is_none();
        let mut sources = Vec::new();
        let mut up = Vec::new();
        let mut links = Vec::new();
        for id in &ids {
            let id = *id;
            let (listed, is_running) = source(&daemon, id).await?;
            sources.push(listed);
            if is_running {
                up.push(InstanceId::from(id.as_uuid()));
            }
            let of = daemon
                .store
                .call(move |store| store.conversation_links(id))
                .await?;
            links.extend(of.into_iter().map(|link| (id, link.session, link.parent)));
        }
        let logs: Vec<(cm_model::InstanceId, PathBuf)> = ids
            .iter()
            .map(|id| {
                let log = daemon.paths.instance_dir(*id);
                (*id, log.join("conversation-origins.jsonl"))
            })
            .collect();
        let cursor = cursor.map(str::to_owned);
        let reader = Arc::clone(&daemon);
        let (page, seen_by, started) = tokio::task::spawn_blocking(move || {
            let shared = if is_every_account {
                share_out(&mut sources)
            } else {
                HashMap::new()
            };
            let deadline = std::time::Instant::now() + LIST_BUDGET;
            let page =
                cm_conversations::history::list(&sources, cursor.as_deref(), limit, deadline)?;
            let seen_by = sharers(
                &shared,
                page.recent.iter().map(|entry| entry.chat.session.as_str()),
            );
            let started = if seen_by.is_empty() {
                HashMap::new()
            } else {
                reader.conversation_index.started(&logs)
            };
            Ok::<_, cm_conversations::history::HistoryError>((page, seen_by, started))
        })
        .await
        .map_err(|error| crate::errors::internal("listing the conversations stopped", &error))?
        .map_err(|error| from_history(&error))?;
        let mut recent = page.recent;
        for entry in &mut recent {
            // A session is one conversation of this computer, under whichever account.
            entry.parent = links
                .iter()
                .find(|(_, session, _)| *session == entry.chat.session)
                .map(|(_, _, parent)| parent.clone());
        }
        let shared = seen_by
            .into_iter()
            .map(|(session, accounts)| {
                let sharing = Sharing {
                    started_by: started
                        .get(&session)
                        .map(|id| InstanceId::from(id.as_uuid())),
                    up: up
                        .iter()
                        .copied()
                        .filter(|id| accounts.contains(id))
                        .collect(),
                    accounts,
                };
                (session, sharing)
            })
            .collect();
        Ok(RecentPage {
            recent,
            cursor: page.cursor,
            shared,
        })
    }

    async fn locate(&self, chat: &ChatRef) -> Result<Location, ApiError> {
        let daemon = self.daemon()?;
        let (list, is_running) = source(&daemon, model_id(chat.instance)).await?;
        if list
            .linux_only
            .iter()
            .any(|known| known.session == chat.session)
        {
            return Ok(Location::Linux { is_running });
        }
        let session = chat.session.clone();
        let found = tokio::task::spawn_blocking(move || {
            let name = format!("{session}.jsonl");
            list.folders
                .iter()
                .find(|folder| {
                    std::fs::symlink_metadata(folder.join(&name)).is_ok_and(|meta| meta.is_file())
                })
                .and_then(|folder| Storage::new(folder, &session).ok())
        })
        .await
        .map_err(|error| crate::errors::internal("finding a conversation stopped", &error))?;
        Ok(found.map_or(Location::Nowhere, Location::Here))
    }

    async fn start_folder(
        &self,
        instance: cm_model::InstanceId,
        folder: &str,
    ) -> Result<String, ApiError> {
        let daemon = self.daemon()?;
        let instance = crate::resolve::instance(&daemon, &instance.to_string()).await?;
        crate::handlers::folders::require_shared(&daemon, &instance, folder).await
    }

    async fn sharing(&self, session: &str) -> Result<Sharing, ApiError> {
        super::record_lookup::sharing(&self.daemon()?, session).await
    }

    async fn record_place(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<Option<RecordPlace>, ApiError> {
        super::record_lookup::record_place(&*self.daemon()?, instance, session).await
    }

    fn reviewing(&self, session: &str) -> Option<cm_model::InstanceId> {
        self.daemon().ok()?.team.reviewing(session)
    }

    async fn is_open_in(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<bool, ApiError> {
        let daemon = self.daemon()?;
        let account = daemon.instances.get(instance).and_then(|handle| {
            let is_running =
                handle.with_status(|status| matches!(status.state, InstanceState::Running));
            is_running.then(|| handle.account().cloned()).flatten()
        });
        let Some(account) = account else {
            return Ok(false);
        };
        let open = tokio::time::timeout(OPEN_WAIT, account.checked_open_conversations())
            .await
            .map_err(|_| ApiError::internal("the account's Linux did not say in time"))??;
        Ok(open
            .iter()
            .any(|open| open.session.eq_ignore_ascii_case(session)))
    }
}
