//! Handing tasks to a team's roles (`teams.createTasks` from the app, and 監工's
//! `create_tasks`/`delegate`): each names its role or says its kind, and dispatch routes it
//! (`docs/team-dispatch.md`〈遞補〉); its eligibility only narrows the role it goes to. The
//! tasks queue in the team, numbered in the team, and the scheduler picks the members.

#[path = "create_conflicts.rs"]
pub(in crate::team) mod conflicts;
#[path = "create_queue.rs"]
mod queue;
#[path = "create_route.rs"]
mod route;
#[path = "create_work.rs"]
pub(in crate::team) mod work;

use std::path::Path;
use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{
    MAX_NEW_TASKS, Team as RoleTeam, TeamJob, TeamMemberName, TeamMemberRef, TeamNewTask, TeamRole,
    TeamSpeaker, TeamWork,
};

use super::super::Team;
use super::super::dispatch::{RouteAsk, Routed};
use super::super::folders::team_place;
use super::duty;
pub(in crate::team) use route::Handed;

/// Who hands the tasks out, and where they report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Dispatch {
    pub(in crate::team) team: String,
    /// The goal whose main conversation hands them out.
    pub(in crate::team) goal: Option<String>,
    /// That conversation (the goal's session): where the tasks' news goes.
    pub(in crate::team) conversation: Option<String>,
    /// The 監工 account handing them out; when the person does, the team's first 監工 account.
    pub(in crate::team) lead: Option<InstanceId>,
    pub(in crate::team) by: TeamSpeaker,
    /// What Claude Manager's own tasks carry (`spawn_task`); `None` for everyone else's.
    pub(in crate::team) spawned: Option<Spawned>,
}

/// What a task Claude Manager hands out itself carries from the start
/// (`docs/team-dispatch.md`〈第 2 階段〉): what it reviews or integrates, and whether only the
/// member it names may take it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Spawned {
    pub(in crate::team) flow: cm_proto::TeamJobFlow,
    pub(in crate::team) is_pinned: bool,
}

/// One task to hand out, and the member `delegate` names for it.
pub(in crate::team) struct NewRoleTask {
    pub(in crate::team) task: TeamNewTask,
    pub(in crate::team) worker: Option<TeamMemberRef>,
}

impl Team {
    /// Queues `tasks` in `dispatch.team`, working in `folder` (one of the team's folders, or a
    /// repository inside one).
    pub(in crate::team) async fn create_role_tasks(
        self: &Arc<Self>,
        dispatch: Dispatch,
        folder: &str,
        tasks: Vec<TeamNewTask>,
    ) -> Result<Vec<TeamJob>, String> {
        let tasks = tasks
            .into_iter()
            .map(|task| NewRoleTask { task, worker: None })
            .collect();
        let handed = self.hand_out(dispatch, folder, tasks).await?;
        handed
            .into_iter()
            .map(|handed| match handed {
                Handed::Queued { job, .. } => Ok(*job),
                // Only 監工's own tasks may end with 監工 doing them (`hand_out`).
                Handed::Lead { .. } => Err("Claude Manager could not place a task".to_owned()),
            })
            .collect()
    }

    /// Routes `tasks` and queues those that go to a role, in `folder`; one answer per task, in
    /// order. One task that cannot be handed out refuses them all.
    pub(in crate::team) async fn hand_out(
        self: &Arc<Self>,
        dispatch: Dispatch,
        folder: &str,
        mut tasks: Vec<NewRoleTask>,
    ) -> Result<Vec<Handed>, String> {
        if self.is_closing() {
            return Err("Claude Manager is stopping".into());
        }
        if tasks.is_empty() || tasks.len() > MAX_NEW_TASKS {
            return Err(format!("give 1 to {MAX_NEW_TASKS} tasks"));
        }
        let team = self
            .role_team(&dispatch.team)
            .await
            .ok_or("there is no such team; it may have been deleted")?;
        let works = described(&mut tasks)?;
        let is_from_lead = dispatch.by == TeamSpeaker::Leader;
        let routed = {
            let asks: Vec<RouteAsk<'_>> = tasks
                .iter()
                .zip(&works)
                .map(|(new, work)| RouteAsk {
                    role: new.task.role.as_deref(),
                    worker: new.worker.as_ref(),
                    work: work.as_ref(),
                    risk: new.task.risk.unwrap_or_default(),
                    eligibility: new.task.eligibility.as_ref(),
                    model: new.task.model.as_deref(),
                    is_from_lead,
                })
                .collect();
            self.route_tasks(&team, &asks).await
        };
        if routed.len() != tasks.len() {
            return Err("Claude Manager could not route every task; none was handed out".into());
        }
        let routed: Vec<Routed> = routed
            .into_iter()
            .enumerate()
            .map(|(index, routed)| match routed {
                Ok(Routed::Lead(_)) if !is_from_lead => Err(format!(
                    "task #{}: Claude Manager could not place it in a role",
                    index + 1
                )),
                Ok(routed) => Ok(routed),
                Err(problem) => Err(format!("task #{}: {problem}", index + 1)),
            })
            .collect::<Result<_, _>>()?;
        let tasks: Vec<TeamNewTask> = tasks.into_iter().map(|new| new.task).collect();
        self.queue_routed(dispatch, &team, folder, tasks, works, routed)
            .await
    }

    /// Account `lead` as `team` names it, else by its own name.
    async fn lead_named(&self, team: &RoleTeam, lead: InstanceId) -> TeamMemberName {
        let worker = TeamMemberRef::Account(lead);
        let named = team
            .roles
            .iter()
            .flat_map(|role| &role.members)
            .find(|member| member.worker == worker)
            .map(|member| member.name.clone());
        let name = match named {
            Some(name) => name,
            None => self
                .store
                .call(|store| store.list_instances())
                .await
                .ok()
                .and_then(|instances| {
                    instances
                        .into_iter()
                        .find(|instance| instance.id == lead)
                        .map(|instance| instance.name.as_str().to_owned())
                })
                .unwrap_or_default(),
        };
        TeamMemberName { worker, name }
    }

    /// The repository around `folder`, which must be in one of `team`'s folders and in a
    /// shared folder.
    pub(in crate::team) async fn team_repository(
        &self,
        team: &RoleTeam,
        folder: &Path,
    ) -> Result<std::path::PathBuf, String> {
        if team.folders.is_empty() {
            return Err(
                "the team has no project folders yet; add one in the team's settings".into(),
            );
        }
        let folders = self
            .store
            .call(|store| store.list_folders())
            .await
            .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
        let (folder, team_folders) = (folder.to_owned(), team.folders.clone());
        tokio::task::spawn_blocking(move || {
            Ok::<_, String>(team_place(&folder, &folders, &team_folders)?.repository)
        })
        .await
        .map_err(|_| "the folder could not be checked".to_owned())?
    }
}

/// The role a task names, which must have members: see [`find_role`]. A role without members
/// could never start one.
pub(in crate::team) fn role_for<'a>(
    team: &'a RoleTeam,
    named: Option<&str>,
) -> Result<&'a TeamRole, String> {
    let role = find_role(team, named)?;
    if role.members.is_empty() {
        return Err(format!(
            "the role {} has no members yet; add some in the team's settings",
            duty::role_name(role)
        ));
    }
    Ok(role)
}

/// The role a task names: its id, the person's name for it, or a preset's English name, in
/// any case; members or not (dispatch routes on from a role without them). 監工 takes no
/// tasks.
pub(in crate::team) fn find_role<'a>(
    team: &'a RoleTeam,
    named: Option<&str>,
) -> Result<&'a TeamRole, String> {
    let named = named
        .map(str::trim)
        .filter(|named| !named.is_empty())
        .ok_or("name the role it goes to (role)")?;
    let wanted = named.to_lowercase();
    let role = team
        .roles
        .iter()
        .find(|role| role.id == named)
        .or_else(|| {
            team.roles.iter().find(|role| {
                role.name
                    .as_deref()
                    .is_some_and(|name| name.to_lowercase() == wanted)
                    || duty::role_name(role).to_lowercase() == wanted
            })
        })
        .ok_or_else(|| {
            format!(
                "the team has no role {}; its roles are {}",
                super::super::stream::clean(named, 40),
                team.roles
                    .iter()
                    .filter(|role| role.id != cm_proto::LEAD_ROLE)
                    .map(duty::role_name)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
    if role.id == cm_proto::LEAD_ROLE {
        return Err("the lead (監工) runs the main conversation and takes no tasks".into());
    }
    Ok(role)
}

/// Takes each task's description out of it, checked; a task must say its kind or name its
/// role (or `delegate` its member).
fn described(tasks: &mut [NewRoleTask]) -> Result<Vec<Option<TeamWork>>, String> {
    tasks
        .iter_mut()
        .enumerate()
        .map(|(index, new)| {
            let shown = |problem: String| format!("task #{}: {problem}", index + 1);
            let work = new
                .task
                .work
                .take()
                .map(work::checked)
                .transpose()
                .map_err(shown)?;
            let has_role = new
                .task
                .role
                .as_deref()
                .is_some_and(|role| !role.trim().is_empty());
            let has_kind = work.as_ref().is_some_and(|work| work.kind.is_some());
            if !has_role && !has_kind && new.worker.is_none() {
                return Err(shown(
                    "give the task a kind, or name the role it goes to (role)".into(),
                ));
            }
            Ok(work)
        })
        .collect()
}

/// The account a team's task names as its `leader`: who handed it out, else the team's
/// first 監工 account, the account the team came from, or its first account anywhere. It
/// shows who dispatched it, keeps its report, and makes an agent's worktree.
fn dispatcher(team: &RoleTeam, lead: Option<InstanceId>) -> Option<InstanceId> {
    let account_of = |member: &cm_proto::TeamMember| match member.worker {
        TeamMemberRef::Account(account) => Some(account),
        TeamMemberRef::Agent(_) => None,
    };
    lead.or_else(|| {
        team.roles
            .iter()
            .filter(|role| role.id == cm_proto::LEAD_ROLE)
            .flat_map(|role| &role.members)
            .find_map(account_of)
    })
    .or(team.from_account)
    .or_else(|| {
        team.roles
            .iter()
            .flat_map(|role| &role.members)
            .find_map(account_of)
    })
}
