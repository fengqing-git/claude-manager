//! The account whose Linux runs git for a team's task that an agent on this computer does: it
//! makes and reads the agent's worktree (`docs/role-teams.md`〈排程與換人〉). Picked when it is
//! needed, not kept with the task, so a dispatching account that was deleted, lost the folder
//! or left 監工 holds nothing up: the goal's 監工 now, when it can change the folder; else a
//! 監工 member of the team that can; else any account of the team that can. While none can,
//! the task waits, saying so.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::{LEAD_ROLE, Team as RoleTeam, TeamMemberRef};
use cm_store::FolderRecord;

use super::super::Team;
use super::super::folders::{can_write_at, shown};
use super::super::note::Note;

/// The team's accounts in the order they are tried: 監工 first, then the other roles', each
/// once.
pub(in crate::team) fn team_accounts(team: &RoleTeam) -> Vec<InstanceId> {
    let leads = team.roles.iter().filter(|role| role.id == LEAD_ROLE);
    let others = team.roles.iter().filter(|role| role.id != LEAD_ROLE);
    let mut accounts = Vec::new();
    for role in leads.chain(others) {
        for member in &role.members {
            if let TeamMemberRef::Account(account) = member.worker
                && !accounts.contains(&account)
            {
                accounts.push(account);
            }
        }
    }
    accounts
}

/// The first of `goal_lead` and `accounts` that still `exists` and may change `repository`.
pub(in crate::team) fn pick(
    goal_lead: Option<InstanceId>,
    accounts: &[InstanceId],
    exists: impl Fn(InstanceId) -> bool,
    folders: &[FolderRecord],
    repository: &Path,
) -> Option<InstanceId> {
    goal_lead
        .into_iter()
        .chain(accounts.iter().copied())
        .filter(|account| exists(*account))
        .find(|account| can_write_at(repository, folders, *account))
}

impl Team {
    /// The account that runs git for task `id`, done by `agent`, with its name; the note says
    /// why none can.
    pub(in crate::team) async fn git_account(
        &self,
        id: &str,
        agent: &str,
    ) -> Result<(InstanceId, String), Note> {
        let found = self.board().get(id).map(|entry| {
            let repository = entry
                .repository()
                .unwrap_or_else(|| PathBuf::from(&entry.job.folder));
            let place = entry.job.place.clone();
            (repository, place)
        });
        let Some((repository, Some(place))) = found else {
            return Err(Note::InvalidFolder);
        };
        let none = || Note::NoTeamAccount {
            agent: agent.to_owned(),
            folder: shown(&repository),
        };
        let team = self.role_team(&place.team).await.ok_or_else(none)?;
        let goal = place.goal.clone();
        let read = self
            .store
            .call(move |store| {
                let lead = match goal.as_deref() {
                    Some(goal) => store.team_goal(goal)?.and_then(|goal| goal.lead),
                    None => None,
                };
                Ok((lead, store.list_instances()?, store.list_folders()?))
            })
            .await;
        let Ok((goal_lead, instances, folders)) = read else {
            return Err(none());
        };
        let account = pick(
            goal_lead,
            &team_accounts(&team),
            |account| instances.iter().any(|instance| instance.id == account),
            &folders,
            &repository,
        )
        .ok_or_else(none)?;
        let name = instances
            .iter()
            .find(|instance| instance.id == account)
            .map_or_else(
                || account.to_string(),
                |instance| instance.name.as_str().to_owned(),
            );
        Ok((account, name))
    }

    /// The account whose Linux runs git for goal `goal`'s integration branch in `repository`
    /// (`docs/team-dispatch.md`〈git 在哪裡跑〉): picked again before each step, as for an agent's
    /// task. `None` while no account of the team can change the folder.
    pub(in crate::team) async fn goal_git_account(
        &self,
        team: &str,
        goal: &str,
        repository: &Path,
    ) -> Option<InstanceId> {
        let team = self.role_team(team).await?;
        let goal = goal.to_owned();
        let (goal_lead, instances, folders) = self
            .store
            .call(move |store| {
                let lead = store.team_goal(&goal)?.and_then(|goal| goal.lead);
                Ok((lead, store.list_instances()?, store.list_folders()?))
            })
            .await
            .inspect_err(|error| {
                tracing::warn!(code = %error.code, "cannot read who may run git for a goal");
            })
            .ok()?;
        pick(
            goal_lead,
            &team_accounts(&team),
            |account| instances.iter().any(|instance| instance.id == account),
            &folders,
            repository,
        )
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{Folder, FolderId, FolderIdentity};
    use cm_proto::{TeamJobState, TeamMember};
    use jiff::Timestamp;

    use super::*;
    use crate::team::board::tests::entry;
    use crate::team::roles::pack::tests::{place, role_team};

    fn member(worker: TeamMemberRef, name: &str) -> TeamMember {
        TeamMember {
            worker,
            name: name.into(),
            concurrency: 1,
            running: 0,
            model: None,
            effort: None,
        }
    }

    /// The account the run uses is read when it starts: one that lost the folder since the
    /// task was handed out gives way to another of the team.
    #[tokio::test]
    async fn a_run_reads_the_account_that_can_change_the_folder_now() {
        let fixture = crate::team::tests::fixture().await;
        let mut team = role_team();
        team.roles[0].members = vec![member(TeamMemberRef::Account(fixture.main), "Main")];
        team.roles[1].members = vec![member(TeamMemberRef::Account(fixture.helper), "Lucky")];
        fixture.team.put_role_team(team).await;
        let mut task = entry("t0001", fixture.main, fixture.helper, TeamJobState::Queued);
        task.job.place = Some(place(Some("coding")));
        task.job.worktree = fixture
            .repo
            .join(".claude/worktrees/cm-codex-t0001")
            .display()
            .to_string();
        fixture.team.board().insert(task);
        let picked = fixture.team.git_account("t0001", "Codex").await.unwrap();
        assert_eq!(picked, (fixture.main, "Main".to_owned()));

        let (folder, main, helper) = (fixture.folder, fixture.main, fixture.helper);
        fixture
            .store
            .call(move |store| store.set_folder_read_only(folder, main, true))
            .await
            .unwrap();
        let picked = fixture.team.git_account("t0001", "Codex").await.unwrap();
        assert_eq!(picked, (fixture.helper, "Lucky".to_owned()));

        fixture
            .store
            .call(move |store| store.set_folder_read_only(folder, helper, true))
            .await
            .unwrap();
        let Err(Note::NoTeamAccount { agent, .. }) =
            fixture.team.git_account("t0001", "Codex").await
        else {
            panic!("nobody can change the folder");
        };
        assert_eq!(agent, "Codex");
    }

    fn folder(writers: &[InstanceId], readers: &[InstanceId]) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: "/Users/me/repo".into(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 1,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: writers.iter().chain(readers).copied().collect(),
            read_only: readers.to_vec(),
        }
    }

    #[test]
    fn the_goals_lead_then_another_lead_then_any_account_that_can_change_the_folder() {
        let (lead, other_lead, coder, gone) = (
            InstanceId::generate(),
            InstanceId::generate(),
            InstanceId::generate(),
            InstanceId::generate(),
        );
        let repository = Path::new("/Users/me/repo");
        let accounts = [gone, other_lead, coder];
        let exists = |account: InstanceId| account != gone;
        let all = [folder(&[lead, other_lead, coder, gone], &[])];
        assert_eq!(
            pick(Some(lead), &accounts, exists, &all, repository),
            Some(lead)
        );
        // The goal's lead only reads it, and the account that handed it out is gone.
        let reads = [folder(&[other_lead, coder, gone], &[lead])];
        assert_eq!(
            pick(Some(lead), &accounts, exists, &reads, repository),
            Some(other_lead)
        );
        let coder_only = [folder(&[coder], &[lead, other_lead])];
        assert_eq!(
            pick(Some(lead), &accounts, exists, &coder_only, repository),
            Some(coder)
        );
        let nobody = [folder(&[], &[lead, other_lead, coder])];
        assert_eq!(
            pick(Some(lead), &accounts, exists, &nobody, repository),
            None
        );
        assert_eq!(
            pick(None, &accounts, exists, &[], repository),
            None,
            "a repository in no shared folder"
        );
    }
}
