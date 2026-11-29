//! The tools that hand out and steer work orders: create, delegate, update, move and
//! reassign (what comes back is settled in `tools_review.rs`). Names the caller gives
//! (helpers or members, tasks, its folder) are resolved here, among what its queue has: an
//! account's own lists, or a role of a 監工's team. The queue itself lives in `team::orders`.

use std::path::PathBuf;
use std::sync::Arc;

use cm_model::InstanceRef;
use cm_proto::{
    MoveTeamTask, TeamEligibility, TeamFallbackStep, TeamMemberRef, TeamNewTask, TeamRole,
    TeamSpeaker, TeamWork, UpdateTeamTask,
};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::args::work::GivenWork;
use super::args::{
    self, CheckedTask, CreateArguments, DelegateArguments, Dependency, EligibilityArguments,
    MoveArguments, ReassignArguments, UpdateArguments, parse,
};
use super::refusal;
use super::view::{self, Names};
use crate::team::Team;
use crate::team::delegate::{Caller, Delegation};
use crate::team::folders::resolve_cwd;
use crate::team::roles::create::work as create_work;
use crate::team::{limits, stream};

pub(super) async fn create(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let CreateArguments { tasks, folder } = parse(arguments)?;
    let tasks = args::check_new_tasks(tasks)?;
    if caller.team().is_some() {
        return Err("a team's tasks go to roles: use the lead's create_tasks".into());
    }
    if let Some(at) = tasks.iter().position(|task| task.role.is_some()) {
        return Err(format!(
            "task #{}: this account's tasks have no roles; leave role out",
            at + 1
        ));
    }
    if let Some(at) = tasks.iter().position(|task| task.work.is_some()) {
        return Err(format!(
            "task #{}: this account's tasks have no kind; leave kind and the other description \
             fields out",
            at + 1
        ));
    }
    let leader = caller.leader;
    team.refuses_old_tasks(leader).await?;
    admit(team, caller).await?;
    let folder = folder_of(team, caller, folder.as_deref()).await?;
    let mut new = Vec::with_capacity(tasks.len());
    for task in tasks {
        new.push(new_task(team, caller, task).await?);
    }
    let created = team
        .create_tasks(leader, &folder, new, TeamSpeaker::Leader)
        .await?;
    for job in &created {
        team.adopt_for_caller(&job.id, caller).await;
    }
    let names = Names::of(team, caller).await;
    // `job` first, as delegate answers: the app links each to its task by it.
    let mut answer = json!({
        "jobs": created
            .iter()
            .map(|job| {
                let mut row = json!({
                    "job": job.id,
                    "id": view::shown_id(job),
                    "title": job.title,
                    "priority": view::priority(job.priority),
                    "state": view::state(job.state),
                });
                if let Some(waiting) = &job.waiting {
                    row["waiting"] = json!(view::wait_reason(waiting, &names));
                }
                row
            })
            .collect::<Vec<_>>(),
    });
    if !team.settings(leader).await?.factory_running {
        answer["note"] = json!(
            "The factory is paused: these tasks start once the user switches it on in Claude Manager."
        );
    }
    Ok(answer)
}

pub(super) async fn delegate(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: DelegateArguments = parse(arguments)?;
    if caller.team().is_some() {
        return Err("a team's tasks go to roles: use the lead's delegate".into());
    }
    team.refuses_old_tasks(caller.leader).await?;
    let criteria = arguments
        .criteria
        .as_deref()
        .map(args::criteria)
        .transpose()?
        .flatten();
    team.delegate(
        caller,
        Delegation {
            account: arguments.account,
            agent: arguments.agent,
            task: arguments.task,
            title: arguments.title,
            criteria,
            priority: arguments.priority.unwrap_or_default(),
            model: arguments.model,
            effort: arguments.effort,
            base: arguments.base,
        },
    )
    .await
}

pub(super) async fn update(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let mut arguments: UpdateArguments = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &arguments.job)?;
    let given = arguments.given_work();
    let work = if given.is_empty() {
        None
    } else {
        Some(described(team, caller, &id, given).await?)
    };
    if arguments.role.is_some() || arguments.eligibility.is_some() || work.is_some() {
        placed_by_owner(team, &id)?;
    }
    let role = match (&arguments.role, caller.team()) {
        (None, _) => None,
        (Some(_), None) => return Err("this account's tasks have no roles".into()),
        (Some(named), Some(team_id)) => {
            let found = team
                .role_team(team_id)
                .await
                .ok_or("this team was deleted, so its tasks are gone")?;
            Some(crate::team::roles::create::role_for(&found, Some(named))?.clone())
        }
    };
    let title = arguments.title.as_deref().map(limits::title).transpose()?;
    if let Some(task) = &arguments.task {
        limits::message(task, "task")?;
    }
    // An empty text removes them.
    let criteria = arguments
        .criteria
        .as_deref()
        .map(|text| args::criteria(text).map(Option::unwrap_or_default))
        .transpose()?;
    let eligibility = match &arguments.eligibility {
        Some(eligibility) => Some(match &role {
            Some(role) => in_role(team, role, eligibility).await?,
            None => eligible_for(team, caller, &id, eligibility).await?,
        }),
        None => None,
    };
    let depends_on = match &arguments.depends_on {
        Some(names) => Some(dependencies(
            team,
            caller,
            &args::dependencies(names, None)?,
        )?),
        None => None,
    };
    let is_empty = title.is_none()
        && arguments.task.is_none()
        && criteria.is_none()
        && arguments.priority.is_none()
        && eligibility.is_none()
        && depends_on.is_none()
        && role.is_none()
        && arguments.risk.is_none()
        && work.is_none();
    if is_empty {
        return Err("give at least one thing to change".into());
    }
    let changed = team
        .update_task(UpdateTeamTask {
            job: id.clone(),
            title,
            task: arguments.task,
            criteria,
            priority: arguments.priority,
            eligibility,
            depends_on,
            risk: arguments.risk,
            folder: None,
            role: role.map(|role| role.id),
            work,
        })
        .await;
    refusal(changed, &arguments.job)?;
    answer(team, caller, &id).await
}

pub(super) async fn move_task(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: MoveArguments = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &arguments.job)?;
    let before = arguments
        .before
        .as_deref()
        .map(|name| view::find(team, caller, name))
        .transpose()?;
    if before.as_deref() == Some(id.as_str()) {
        return Err("a task cannot move before itself".into());
    }
    let moved = team
        .move_task(MoveTeamTask {
            job: id.clone(),
            priority: arguments.priority,
            before,
        })
        .await;
    refusal(moved, &arguments.job)?;
    answer(team, caller, &id).await
}

pub(super) async fn reassign(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: ReassignArguments = parse(arguments)?;
    caller.admitted(team).await?;
    let id = view::find(team, caller, &arguments.job)?;
    placed_by_owner(team, &id)?;
    if arguments.eligibility.is_some() && arguments.to.is_some() {
        return Err("give eligibility or to, not both".into());
    }
    let eligibility = match &arguments.eligibility {
        Some(eligibility) => Some(eligible_for(team, caller, &id, eligibility).await?),
        None => None,
    };
    let to = match &arguments.to {
        Some(name) => {
            let role = task_role(team, caller, &id)
                .await?
                .ok_or("this account's tasks have no roles: give eligibility instead")?;
            Some(member_named(team, &role, name, None).await?)
        }
        None => None,
    };
    let moved = team
        .reassign_to(&id, eligibility, to, TeamSpeaker::Leader)
        .await;
    refusal(moved, &arguments.job)?;
    answer(team, caller, &id).await
}

/// Handing out tasks: the caller may, and has not done so too often this minute. Each call
/// counts once, however many tasks it carries. A 監工 counts against its team, as often as
/// the team may start runs, and against its account across all the teams it leads; an old
/// main account against itself.
pub(in crate::team) async fn admit(team: &Team, caller: &Caller) -> Result<(), String> {
    let leader = caller.leader;
    let now = Instant::now();
    match caller.team() {
        Some(id) => {
            let found = team
                .role_team(id)
                .await
                .ok_or("this team was deleted, so its tasks are gone")?;
            let per_minute = crate::team::scheduler::roles::starts_per_minute(&found);
            let most = crate::team::scheduler::roles::MAX_STARTS_PER_MINUTE;
            let mut dispatches = team
                .roles
                .dispatches
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if dispatches.teams.remaining(id.to_owned(), now, per_minute) == 0 {
                return Err(format!(
                    "this team handed over tasks {per_minute} times in the last minute; try \
                     again shortly"
                ));
            }
            if dispatches.accounts.remaining(leader, now, most) == 0 {
                return Err(format!(
                    "this account handed over tasks {most} times in the last minute across \
                     the teams it leads; try again shortly"
                ));
            }
            dispatches.teams.admit(id.to_owned(), now, per_minute);
            dispatches.accounts.admit(leader, now, most);
        }
        None => {
            let per_minute = team.caps(leader).await.per_minute;
            let is_admitted = team
                .rate
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .admit(leader, now, per_minute);
            if !is_admitted {
                return Err(format!(
                    "this account handed over tasks {per_minute} times in the last minute; try \
                     again shortly"
                ));
            }
        }
    }
    caller.admitted_to_hand(team).await
}

/// The folder the tasks work in, on this computer: the one named (as Linux sees it), or the
/// session's own. It must lie in a folder shared with the main account.
async fn folder_of(team: &Team, caller: &Caller, named: Option<&str>) -> Result<String, String> {
    let cwd = match named {
        Some(path) => cm_instance::host_path(path.trim()).ok_or_else(|| {
            format!(
                "{} is not an absolute folder path",
                stream::clean(path, 100)
            )
        })?,
        None => caller.cwd.clone(),
    };
    let folders = team
        .store
        .call(|store| store.list_folders())
        .await
        .map_err(|_| "Claude Manager could not read its shared folders".to_owned())?;
    let leader = caller.leader;
    let resolved: PathBuf =
        tokio::task::spawn_blocking(move || resolve_cwd(&cwd, &folders, leader))
            .await
            .map_err(|_| "the working folder could not be checked".to_owned())??;
    Ok(resolved.display().to_string())
}

async fn new_task(team: &Team, caller: &Caller, task: CheckedTask) -> Result<TeamNewTask, String> {
    let eligibility = eligible(team, caller, &task.eligibility).await?;
    let depends_on = dependencies(team, caller, &task.depends_on)?;
    Ok(TeamNewTask {
        title: task.title,
        task: task.task,
        criteria: task.criteria,
        priority: Some(task.priority),
        risk: Some(task.risk),
        eligibility: (!eligibility.is_anyone()).then_some(eligibility),
        depends_on,
        base: task.base,
        model: task.model,
        effort: task.effort,
        timeout_minutes: None,
        work: None,
        role: task.role,
    })
}

/// A team task's description with what `update_task` gives in place of what it said; checks
/// the call names must be ones the project allows.
async fn described(
    team: &Team,
    caller: &Caller,
    id: &str,
    given: GivenWork,
) -> Result<TeamWork, String> {
    let Some(team_id) = caller.team() else {
        return Err(
            "this account's tasks have no kind; leave kind and the other description fields out"
                .into(),
        );
    };
    let (current, folder) = {
        let board = team.board();
        let entry = board.get(id).ok_or("the task is not one of this team's")?;
        let folder = if entry.job.folder.is_empty() {
            entry.repository()
        } else {
            Some(PathBuf::from(&entry.job.folder))
        };
        (
            entry
                .job
                .place
                .as_ref()
                .and_then(|place| place.work.clone()),
            folder,
        )
    };
    // Checks it had stay; only those the call names are looked up again.
    let names_checks = given
        .checks
        .as_ref()
        .is_some_and(|checks| !checks.is_empty());
    let work = create_work::checked(given.over(current))?;
    if names_checks {
        let allowed = match &folder {
            Some(folder) => team.allowed_checks(team_id, folder).await,
            None => Vec::new(),
        };
        let allowed: Vec<&str> = allowed.iter().map(String::as_str).collect();
        create_work::allowed(&work, &allowed)?;
    }
    Ok(work)
}

/// A task the user placed or pinned (`teams.placeTask`) stays where the user put it: only the
/// user moves it.
fn placed_by_owner(team: &Team, id: &str) -> Result<(), String> {
    let is_owners = team
        .board()
        .get(id)
        .and_then(|entry| entry.job.place.as_ref()?.placement.as_ref())
        .is_some_and(|placement| placement.step == TeamFallbackStep::Owner || placement.is_pinned);
    if is_owners {
        return Err(
            "the user placed this task by hand (placed_by_owner): only the user moves it, \
             changes who may take it or what it is, in Claude Manager"
                .into(),
        );
    }
    Ok(())
}

/// Who may do a task, by id, among the accounts and agents the main account lists.
async fn eligible(
    team: &Team,
    caller: &Caller,
    named: &EligibilityArguments,
) -> Result<TeamEligibility, String> {
    args::check_eligibility(named)?;
    let mut eligibility = TeamEligibility::default();
    for name in &named.accounts {
        let account = team.helper(caller.leader, name.trim()).await?;
        if !eligibility.accounts.contains(&account.id) {
            eligibility.accounts.push(account.id);
        }
    }
    if !named.agents.is_empty() {
        let listed = team.listed_agents(caller.leader).await;
        for name in &named.agents {
            let name = name.trim();
            let agent = listed
                .iter()
                .map(|(agent, _)| agent)
                .find(|agent| agent.id == name || agent.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| {
                    format!(
                        "{} is not one of the agents this account may hand tasks to; the helpers tool lists them",
                        stream::clean(name, 60)
                    )
                })?;
            if !eligibility.agents.contains(&agent.id) {
                eligibility.agents.push(agent.id.clone());
            }
        }
    }
    for kind in &named.kinds {
        if !eligibility.kinds.contains(kind) {
            eligibility.kinds.push(*kind);
        }
    }
    Ok(eligibility)
}

/// Who may do a task already in the caller's queue: among an account's own lists, or among
/// the members of the task's role.
async fn eligible_for(
    team: &Team,
    caller: &Caller,
    id: &str,
    named: &EligibilityArguments,
) -> Result<TeamEligibility, String> {
    match task_role(team, caller, id).await? {
        Some(role) => in_role(team, &role, named).await,
        None => eligible(team, caller, named).await,
    }
}

/// The role of a 監工's task, as its team has it now; `None` for an account's own task.
async fn task_role(team: &Team, caller: &Caller, id: &str) -> Result<Option<TeamRole>, String> {
    let Some(team_id) = caller.team() else {
        return Ok(None);
    };
    let role = team
        .board()
        .get(id)
        .and_then(|entry| entry.role().map(|(_, role)| role.to_owned()))
        .ok_or("the task is not one of this team's")?;
    let found = team
        .role_team(team_id)
        .await
        .ok_or("this team was deleted, so its tasks are gone")?;
    super::read::named_role(&found, &role).cloned().map(Some)
}

/// Who may do a task of `role`, by id, among its members: eligibility only narrows a role.
pub(in crate::team) async fn in_role(
    team: &Team,
    role: &TeamRole,
    named: &EligibilityArguments,
) -> Result<TeamEligibility, String> {
    args::check_eligibility(named)?;
    let mut eligibility = TeamEligibility::default();
    for name in &named.accounts {
        if let TeamMemberRef::Account(account) =
            member_named(team, role, name, Some(MemberKind::Account)).await?
            && !eligibility.accounts.contains(&account)
        {
            eligibility.accounts.push(account);
        }
    }
    for name in &named.agents {
        if let TeamMemberRef::Agent(agent) =
            member_named(team, role, name, Some(MemberKind::Agent)).await?
            && !eligibility.agents.contains(&agent)
        {
            eligibility.agents.push(agent);
        }
    }
    for kind in &named.kinds {
        if !eligibility.kinds.contains(kind) {
            eligibility.kinds.push(*kind);
        }
    }
    Ok(eligibility)
}

/// An account or an agent, when a name must be one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum MemberKind {
    Account,
    Agent,
}

/// The member of `role` that `name` names: by its name as the roles tool lists it, an
/// agent's id, or an account's command (`claudeN`) or id.
pub(in crate::team) async fn member_named(
    team: &Team,
    role: &TeamRole,
    name: &str,
    kind: Option<MemberKind>,
) -> Result<TeamMemberRef, String> {
    let name = name.trim();
    let is_kind = |member: &TeamMemberRef| match (kind, member) {
        (None, _)
        | (Some(MemberKind::Account), TeamMemberRef::Account(_))
        | (Some(MemberKind::Agent), TeamMemberRef::Agent(_)) => true,
        (Some(_), _) => false,
    };
    let refused = || {
        format!(
            "{} is not {} of the role {}; the roles tool lists its members",
            stream::clean(name, 60),
            match kind {
                Some(MemberKind::Account) => "an account member",
                Some(MemberKind::Agent) => "an agent member",
                None => "a member",
            },
            crate::team::roles::duty::role_name(role)
        )
    };
    if name.is_empty() || name.chars().count() > 200 {
        return Err(refused());
    }
    if let Some(found) = role
        .members
        .iter()
        .find(|member| is_kind(&member.worker) && member.name.eq_ignore_ascii_case(name))
        .or_else(|| {
            role.members
                .iter()
                .find(|member| member.worker == TeamMemberRef::Agent(name.to_owned()))
        })
        .filter(|member| is_kind(&member.worker))
    {
        return Ok(found.worker.clone());
    }
    if kind == Some(MemberKind::Agent) {
        return Err(refused());
    }
    let parsed = InstanceRef::parse(name);
    let account = team
        .store
        .call(move |store| match parsed {
            InstanceRef::Id(id) => store.instance(id),
            InstanceRef::Slot(slot) => store.instance_by_slot(slot),
            InstanceRef::Name(name) => store.instance_by_name(&name),
        })
        .await
        .map_err(|_| "Claude Manager could not read its accounts".to_owned())?
        .map(|instance| TeamMemberRef::Account(instance.id));
    match account {
        Some(account) if role.members.iter().any(|member| member.worker == account) => Ok(account),
        _ => Err(refused()),
    }
}

/// Dependencies as the queue takes them: ids of the caller's tasks, or `#n`.
pub(in crate::team) fn dependencies(
    team: &Team,
    caller: &Caller,
    named: &[Dependency],
) -> Result<Vec<String>, String> {
    named
        .iter()
        .map(|dependency| match dependency {
            Dependency::Task(name) => view::find(team, caller, name),
            Dependency::Sibling(at) => Ok(format!("#{}", at + 1)),
        })
        .collect()
}

/// The task as the tools show it after a change.
pub(in crate::team) async fn answer(
    team: &Team,
    caller: &Caller,
    id: &str,
) -> Result<Value, String> {
    let names = Names::of(team, caller).await;
    view::snapshot(team, id, &names, false)
        .await
        .ok_or_else(|| format!("there is no task {}", names.get(id)))
}
