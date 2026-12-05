//! A `host` connection's jobs folder, and which crew conversation is behind it.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_model::InstanceId;

use super::record::{CONNECTION_FILE, ConnectionNote, read_json, write_json};
use super::types::JobOwner;
use super::{HostJobs, now_ms};
use crate::mcp::protocol::HubCaller;

/// Callers remembered for attributing their connections.
const MAX_CALLERS: usize = 4096;

/// One Claude Code process of an account: its conversation, or its pid when it began with none.
pub(super) type CallerKey = (InstanceId, String);

pub(super) fn caller_key(
    instance: InstanceId,
    pid: Option<u32>,
    session: Option<&str>,
) -> Option<CallerKey> {
    match session {
        Some(session) => Some((instance, session.to_owned())),
        None => pid.map(|pid| (instance, format!("pid {pid}"))),
    }
}

#[derive(Default)]
pub(super) struct Live {
    /// Connections whose programs run, by id.
    pub(super) open: HashMap<String, Open>,
    pub(super) callers: HashMap<CallerKey, JobOwner>,
}

pub(super) struct Open {
    pub(super) instance: InstanceId,
    pub(super) folder: PathBuf,
    caller: Option<CallerKey>,
    pub(super) owner: Option<JobOwner>,
}

/// A live `host` connection's jobs folder. [`JobsConnection::close`] it once its program has
/// ended; dropping it only forgets that it is live.
pub(crate) struct JobsConnection {
    jobs: Arc<HostJobs>,
    id: String,
    folder: PathBuf,
}

impl JobsConnection {
    /// The arguments with which cm-hostctl records into the folder.
    pub(crate) fn arguments(&self) -> [String; 2] {
        [
            "--jobs".to_owned(),
            self.folder.to_string_lossy().into_owned(),
        ]
    }

    /// Stops what the ended program left running and records how that ended.
    pub(crate) async fn close(self) {
        let (id, folder) = (self.id.clone(), self.folder.clone());
        self.jobs
            .blocking(move |jobs| jobs.close_now(&id, &folder))
            .await;
    }
}

impl Drop for JobsConnection {
    fn drop(&mut self) {
        self.jobs.lock().open.remove(&self.id);
    }
}

impl HostJobs {
    /// The jobs folder of a `host` connection about to start; `None` when none can be made,
    /// and the connection then records nothing.
    pub(crate) async fn open(
        self: &Arc<Self>,
        instance: InstanceId,
        caller: Option<&HubCaller>,
    ) -> Option<JobsConnection> {
        let id = uuid::Uuid::now_v7().to_string();
        let folder = self.jobs_folder(instance)?.join(&id);
        let note = ConnectionNote {
            caller_pid: caller.map(|caller| caller.pid),
            session: caller.and_then(|caller| caller.session.clone()),
            opened_ms: now_ms(),
            owner: None,
        };
        let connection = JobsConnection {
            jobs: Arc::clone(self),
            id: id.clone(),
            folder: folder.clone(),
        };
        let registered = self
            .blocking(move |jobs| jobs.register(instance, id, folder, note))
            .await?;
        match registered {
            Ok(()) => Some(connection),
            Err(error) => {
                tracing::warn!(%instance, %error, "host jobs of this connection are not recorded");
                None
            }
        }
    }

    fn register(
        &self,
        instance: InstanceId,
        id: String,
        folder: PathBuf,
        mut note: ConnectionNote,
    ) -> io::Result<()> {
        let caller = caller_key(instance, note.caller_pid, note.session.as_deref());
        // Held while the folder is made, so it is never removed as an ended one.
        let mut live = self.lock();
        cm_platform::create_private_dir(&folder).map_err(io::Error::other)?;
        note.owner = caller
            .as_ref()
            .and_then(|key| live.callers.get(key))
            .cloned();
        write_json(&folder.join(CONNECTION_FILE), &note)?;
        live.open.insert(
            id,
            Open {
                instance,
                folder,
                caller,
                owner: note.owner,
            },
        );
        Ok(())
    }

    /// Learns which crew conversation a caller is, from its connection to its crew server.
    pub(crate) async fn note_caller(
        self: &Arc<Self>,
        instance: InstanceId,
        caller: &HubCaller,
        owner: JobOwner,
    ) {
        if let Some(key) = caller_key(instance, Some(caller.pid), caller.session.as_deref()) {
            self.blocking(move |jobs| jobs.remember(key, owner)).await;
        }
    }

    pub(super) fn remember(&self, key: CallerKey, owner: JobOwner) {
        let mut live = self.lock();
        if live.callers.len() >= MAX_CALLERS && !live.callers.contains_key(&key) {
            live.callers.clear();
        }
        live.callers.insert(key.clone(), owner.clone());
        for open in live.open.values_mut() {
            if open.caller.as_ref() == Some(&key) && open.owner.as_ref() != Some(&owner) {
                open.owner = Some(owner.clone());
                persist_owner(&open.folder, &owner);
            }
        }
    }
}

pub(super) fn persist_owner(folder: &Path, owner: &JobOwner) {
    let path = folder.join(CONNECTION_FILE);
    let mut note: ConnectionNote = read_json(&path).unwrap_or_default();
    note.owner = Some(owner.clone());
    if let Err(error) = write_json(&path, &note) {
        tracing::warn!(%error, "could not note whose host jobs these are");
    }
}
