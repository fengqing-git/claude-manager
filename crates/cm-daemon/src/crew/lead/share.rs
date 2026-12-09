//! The goal's folder for its lead: a lead the folder is not shared with yet gets it, able to
//! change it, as it takes the goal (at the start and at every change of leads), the same way a
//! task's folder is given to the member doing it (`crate::sharing::share_for_task`). Only the
//! shared folder record the goal's folder lies in, never one wider than the project's
//! (`crew/folder.rs`), only while the folder rules allow it, and only while the folder is still
//! one of the project's; a lead it cannot be given to is passed over, saying why.

use std::path::Path;

use cm_model::{FolderId, InstanceId};
use cm_proto::CrewGoalWaitWhy;
use cm_store::{FolderRecord, TaskShare};

use crate::crew::folder::{self, Need};
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;

/// Whether a lead can work in the goal's folder.
pub(super) enum Access {
    /// It may change it already.
    Writable,
    /// It will be given the folder as it takes the goal.
    Shareable,
    /// What it would need is wider than the project: only the person gives it.
    Wider(FolderId, String),
    /// Why it cannot be given the folder now, said with what to do.
    Refused(Why),
}

/// Why a lead cannot change a goal's folder: in words, and for the person's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Why {
    pub(super) words: String,
    pub(super) why: Option<CrewGoalWaitWhy>,
}

impl From<String> for Why {
    fn from(words: String) -> Self {
        Self { words, why: None }
    }
}

/// Why a lead is not given the folder by itself.
enum Kept {
    Wider(FolderId, String),
    Refused(Why),
}

/// The shared folder `account` is to be given to lead a goal in `folder`, `None` when it may
/// change it already.
fn needed<'a>(
    folder: &str,
    project: &[String],
    records: &'a [FolderRecord],
    account: InstanceId,
) -> Result<Option<&'a FolderRecord>, Kept> {
    let need = folder::need(Path::new(folder), project, records, account);
    let is_the_projects = project.iter().any(|found| found == folder);
    match need {
        Need::Nothing => Ok(None),
        Need::NotShared => Err(Kept::Refused(Why {
            words: format!("{folder} is no longer in a folder shared with accounts"),
            why: Some(CrewGoalWaitWhy::NotShared),
        })),
        Need::Give(_) | Need::Wider(_) if !is_the_projects => Err(Kept::Refused(Why {
            words: NOT_THE_PROJECTS.to_owned(),
            why: Some(CrewGoalWaitWhy::NotTheProjects),
        })),
        Need::Give(record) => Ok(Some(record)),
        Need::Wider(record) => Err(Kept::Wider(record.folder.id, record.folder.path.clone())),
    }
}

/// Why a goal waits for a lead that would need the wider folder `path`.
pub(super) fn wider(path: &str) -> Why {
    Why {
        words: format!(
            "the project's folder is inside {path}, which is wider than the project; only the \
             user lets another account use all of it"
        ),
        why: Some(CrewGoalWaitWhy::WiderFolder),
    }
}

async fn records(daemon: &Daemon) -> Result<Vec<FolderRecord>, String> {
    daemon
        .store
        .call(|store| store.list_folders())
        .await
        .map_err(|_| "Claude Manager could not read its shared folders".to_owned())
}

const NOT_THE_PROJECTS: &str = "the folder is no longer one of the project's, so it is not given \
    to its pilots; add it to the project again, or share it with this account";

/// `project`: the project's folders now.
pub(super) async fn access(
    daemon: &Daemon,
    account: InstanceId,
    folder: &str,
    project: &[String],
) -> Access {
    let records = match records(daemon).await {
        Ok(records) => records,
        Err(why) => return Access::Refused(why.into()),
    };
    let record = match needed(folder, project, &records, account) {
        Ok(None) => return Access::Writable,
        Ok(Some(record)) => record,
        Err(Kept::Refused(why)) => return Access::Refused(why),
        Err(Kept::Wider(folder, path)) => return Access::Wider(folder, path),
    };
    match crate::sharing::shareable(daemon, record.clone()).await {
        Ok(()) => Access::Shareable,
        Err(why) => Access::Refused(why.into()),
    }
}

/// Gives `account` the folder of `goal` before it takes the goal; nothing when it may change
/// it already. `project`: the project's folders now.
pub(super) async fn give(
    daemon: &Daemon,
    account: InstanceId,
    goal: &LeadGoal,
    project: &[String],
) -> Result<(), Why> {
    let records = records(daemon).await?;
    let record = match needed(&goal.folder, project, &records, account) {
        Ok(None) => return Ok(()),
        Ok(Some(record)) => record,
        Err(Kept::Refused(why)) => return Err(why),
        Err(Kept::Wider(_, path)) => return Err(wider(&path)),
    };
    let share = TaskShare {
        leader: account,
        job: goal.id.clone(),
        label: goal.title.clone(),
    };
    let changed = crate::sharing::share_for_task(daemon, record.folder.id, account, share).await?;
    if changed.is_some() {
        tracing::info!(goal = goal.id, instance = %account, "shared a goal's folder with its lead");
    }
    Ok(())
}
