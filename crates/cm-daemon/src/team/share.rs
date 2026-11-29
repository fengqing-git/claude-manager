//! The account that is to work on a task gets the task's folder, able to change it, before it
//! starts (`docs/delegation.md`〈自動共用資料夾〉): one the user did not share with it is
//! shared, one it only reads becomes one it may change, and either stays that way for later
//! tasks. Handing out a task or letting one go on first makes sure the folder can be given, so
//! a folder that cannot is refused with the reason before anyone starts.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_store::{FolderRecord, TaskShare};

use super::Team;
use super::folders::{folders_holding, shared_folder, shown};
use super::linux::FolderShare;
use super::note::Note;

impl Team {
    /// Whether `folder` can be given to `helper` as its task starts, when it is not its yet;
    /// the refusal says why and what to do.
    pub(super) async fn check_shareable(
        &self,
        folder: &FolderRecord,
        helper: InstanceId,
        name: &str,
    ) -> Result<(), String> {
        if folder.can_write(helper) {
            return Ok(());
        }
        let path = shown(Path::new(&folder.folder.path));
        self.linux.shareable(folder.clone()).await.map_err(|why| {
            format!(
                "{name} cannot work in {path} yet: Claude Manager shares the folder with \
                     {name} as the task starts, but {why}"
            )
        })
    }

    /// Gives `helper` the folder of task `id` before it works there, as the user would; the
    /// note says why it could not.
    pub(super) async fn share_with_helper(
        &self,
        id: &str,
        helper: InstanceId,
        name: &str,
    ) -> Result<(), Note> {
        let failed = |problem: String| Note::FolderNotShared {
            helper: name.to_owned(),
            problem: Some(problem),
        };
        let found = self.board().get(id).map(|entry| {
            let repository = entry
                .repository()
                .unwrap_or_else(|| PathBuf::from(&entry.job.folder));
            let is_team = super::roles::place::is_team_owned(&entry.job);
            (
                entry.job.leader,
                repository,
                entry.job.title.clone(),
                is_team,
            )
        });
        let Some((leader, repository, title, is_team)) = found else {
            return Ok(());
        };
        let folders = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| failed("Claude Manager could not read its shared folders".into()))?;
        // A team's task works in the team's folder, whoever handed it out: the account that
        // did may have been deleted or lost the folder since. An old task's repository no
        // longer shared with its main account fails where it is used, as before.
        let folder = if is_team {
            let holding: Vec<&FolderRecord> = folders_holding(&repository, &folders).collect();
            if holding.iter().any(|folder| folder.can_write(helper)) {
                return Ok(());
            }
            holding.first().copied()
        } else {
            shared_folder(&repository, &folders, leader)
        };
        let Some(folder) = folder else {
            return Ok(());
        };
        if folder.can_write(helper) {
            return Ok(());
        }
        let share = FolderShare {
            folder: folder.folder.id,
            account: helper,
            task: TaskShare {
                leader,
                job: id.to_owned(),
                label: title,
            },
        };
        self.linux.share_folder(share).await.map_err(failed)
    }
}
