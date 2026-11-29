//! The goal's folder for its lead (`docs/role-teams.md`〈在哪裡跑〉, owner decision of
//! 2026-11-27): a lead the folder is not shared with yet gets it, able to change it, as it
//! takes the goal (at the start and on every switch), the same way a task's folder is given to
//! the member doing it (`crate::sharing::share_for_task`). Only the shared folder record the
//! goal's folder lies in, only while the folder rules allow it, and only while the folder is
//! still one of the team's; a lead it cannot be given to is passed over, saying why.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_store::{FolderRecord, TaskShare, TeamGoalRecord};

use crate::daemon::Daemon;

/// Whether a lead can work in the goal's folder.
pub(super) enum Access {
    /// It may change it already.
    Writable,
    /// It will be given the folder as it takes the goal.
    Shareable,
    /// Why it cannot be given the folder now, said with what to do.
    Refused(String),
}

/// A path without Windows' `\\?\` prefix, as the folder records keep it.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if cfg!(windows) && rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path.to_owned(),
    }
}

/// The shared folder `folder` lies in, the innermost one.
fn record_of<'a>(folder: &str, records: &'a [FolderRecord]) -> Option<&'a FolderRecord> {
    let folder = plain(Path::new(folder));
    records
        .iter()
        .filter(|record| crate::mcp::is_within(&folder, &plain(Path::new(&record.folder.path))))
        .max_by_key(|record| record.folder.path.len())
}

async fn records(daemon: &Daemon) -> Result<Vec<FolderRecord>, String> {
    daemon
        .store
        .call(|store| store.list_folders())
        .await
        .map_err(|_| "Claude Manager could not read its shared folders".to_owned())
}

const NOT_TEAMS: &str = "the folder is no longer one of the team's, so it is not given to its \
    leads; add it to the team again, or share it with this account";

/// `may_share`: the folder is still one of the team's.
pub(super) async fn access(
    daemon: &Daemon,
    member: InstanceId,
    folder: &str,
    may_share: bool,
) -> Access {
    let records = match records(daemon).await {
        Ok(records) => records,
        Err(why) => return Access::Refused(why),
    };
    let Some(record) = record_of(folder, &records) else {
        return Access::Refused(format!(
            "{folder} is no longer in a folder shared with accounts"
        ));
    };
    if record.can_write(member) {
        return Access::Writable;
    }
    if !may_share {
        return Access::Refused(NOT_TEAMS.to_owned());
    }
    match crate::sharing::shareable(daemon, record.clone()).await {
        Ok(()) => Access::Shareable,
        Err(why) => Access::Refused(why),
    }
}

/// Gives `member` the folder of `goal` before it takes the goal; nothing when it may change
/// it already. `may_share`: the folder is still one of the team's.
pub(super) async fn give(
    daemon: &Daemon,
    member: InstanceId,
    goal: &TeamGoalRecord,
    may_share: bool,
) -> Result<(), String> {
    let folder = &goal.folder;
    let records = records(daemon).await?;
    let record = record_of(folder, &records)
        .ok_or_else(|| format!("{folder} is no longer in a folder shared with accounts"))?;
    if record.can_write(member) {
        return Ok(());
    }
    if !may_share {
        return Err(NOT_TEAMS.to_owned());
    }
    let share = TaskShare {
        leader: member,
        job: goal.id.clone(),
        label: goal.title.clone(),
    };
    let changed = crate::sharing::share_for_task(daemon, record.folder.id, member, share).await?;
    if changed.is_some() {
        tracing::info!(goal = goal.id, instance = %member, "shared a goal's folder with its lead");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use cm_model::{Folder, FolderId, FolderIdentity};

    use super::*;

    fn record(path: &str) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.to_owned(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 0,
                },
                created_at: jiff::Timestamp::UNIX_EPOCH,
            },
            instances: Vec::new(),
            read_only: Vec::new(),
        }
    }

    #[test]
    fn a_goals_folder_is_in_the_innermost_shared_folder_that_holds_it() {
        let records = [
            record("/Users/u/dev"),
            record("/Users/u/dev/app"),
            record("/Users/u/other"),
        ];
        let found = record_of("/Users/u/dev/app/web", &records).unwrap();
        assert_eq!(found.folder.path, "/Users/u/dev/app");
        assert!(
            record_of("/Users/u/devtools", &records).is_none(),
            "not a sibling's"
        );
    }
}
