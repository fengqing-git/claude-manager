//! 監工's `create_tasks` and `delegate`: tasks for the team, which dispatch routes to its roles
//! by their kind or the role they name (`docs/team-dispatch.md`), and the scheduler gives to
//! the roles' members. Eligibility, or delegate's member, only narrows where they go. They
//! report to the goal's main conversation, and the answer says where each went.

use std::path::Path;
use std::sync::Arc;

use cm_proto::{
    LEAD_ROLE, TaskPlatform, TaskSize, Team as RoleTeam, TeamEligibility, TeamMemberRef,
    TeamNewTask, TeamPriority, TeamRisk, TeamSpeaker, WorkKind, WorkerEngine,
};
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use super::outcomes;
use crate::team::Team;
use crate::team::delegate::Caller;
use crate::team::roles::create::{Dispatch, Handed, NewRoleTask, find_role, role_for, work};
use crate::team::tools::args::work::{GivenWork, listed};
use crate::team::tools::args::{self, CreateArguments, EligibilityArguments, parse};
use crate::team::tools::orders::{MemberKind, admit, dependencies, in_role, member_named};
use crate::team::tools::read::factory_running;
use crate::team::tools::view::Names;
use crate::team::{limits, models, stream};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DelegateArguments {
    role: String,
    account: Option<String>,
    agent: Option<String>,
    task: String,
    title: String,
    criteria: Option<String>,
    priority: Option<TeamPriority>,
    risk: Option<TeamRisk>,
    #[serde(default)]
    depends_on: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    base: Option<String>,
    kind: Option<WorkKind>,
    size: Option<TaskSize>,
    platform: Option<TaskPlatform>,
    #[serde(default)]
    areas: Vec<String>,
    engine: Option<WorkerEngine>,
    #[serde(default)]
    checks: Vec<String>,
    estimate_minutes: Option<u32>,
    #[serde(default)]
    no_conflict_with: Vec<String>,
    milestone: Option<String>,
    #[serde(default, rename = "timeout_minutes")]
    _timeout_minutes: Option<IgnoredAny>,
}

pub(super) async fn create(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let CreateArguments { tasks, folder } = parse(arguments)?;
    let tasks = args::check_new_tasks(tasks)?;
    let found = team_of(team, caller).await?;
    let mut new = Vec::with_capacity(tasks.len());
    for (at, task) in tasks.into_iter().enumerate() {
        let shown = |problem: String| format!("task #{}: {problem}", at + 1);
        let has_kind = task.work.as_ref().is_some_and(|work| work.kind.is_some());
        let role = match task.role.as_deref() {
            Some(named) => Some(find_role(&found, Some(named)).map_err(shown)?),
            None if has_kind => None,
            None => {
                return Err(shown(
                    "give the task a kind, or name the role it goes to (role)".into(),
                ));
            }
        };
        let eligibility = match role.filter(|role| !role.members.is_empty()) {
            Some(role) => in_role(team, role, &task.eligibility).await,
            None => in_team(team, &found, &task.eligibility).await,
        }
        .map_err(shown)?;
        let depends_on = dependencies(team, caller, &task.depends_on).map_err(shown)?;
        new.push(NewRoleTask {
            task: TeamNewTask {
                title: task.title,
                task: task.task,
                role: role.map(|role| role.id.clone()),
                criteria: task.criteria,
                priority: Some(task.priority),
                risk: Some(task.risk),
                eligibility: (!eligibility.is_anyone()).then_some(eligibility),
                depends_on,
                base: task.base,
                model: task.model,
                effort: task.effort,
                timeout_minutes: None,
                work: task.work,
            },
            worker: None,
        });
    }
    admit(team, caller).await?;
    let folder = folder_of(&found, folder.as_deref())?;
    let handed = team.hand_out(dispatch(caller), &folder, new).await?;
    let names = Names::of(team, caller).await;
    let mut answer = json!({
        "jobs": handed
            .iter()
            .enumerate()
            .map(|(at, handed)| outcomes::row(at, handed, &names))
            .collect::<Vec<_>>(),
    });
    let mut notes = Vec::new();
    if !factory_running(team, caller).await? {
        notes.push(PAUSED.to_owned());
    }
    notes.extend(matrix_reminder(team, caller, &handed).await);
    if !notes.is_empty() {
        answer["note"] = json!(notes.join(" "));
    }
    Ok(answer)
}

/// That the goal's final acceptance checks nothing on a platform these tasks must work on, once
/// per platform (`docs/team-dispatch.md`〈`linux_and_mac`〉).
async fn matrix_reminder(team: &Team, caller: &Caller, handed: &[Handed]) -> Option<String> {
    let goal = &caller.lead.as_ref()?.goal;
    let queued: Vec<&cm_proto::TeamJob> = handed
        .iter()
        .filter_map(|handed| match handed {
            Handed::Queued { job, .. } => Some(job.as_ref()),
            Handed::Lead { .. } => None,
        })
        .collect();
    let repository = &queued.first()?.folder;
    let platforms = queued.iter().filter_map(|job| {
        job.place
            .as_ref()
            .and_then(|place| place.work.as_ref())
            .and_then(|work| work.platform)
    });
    team.matrix_reminder(goal, repository, platforms).await
}

pub(super) async fn delegate(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let arguments: DelegateArguments = parse(arguments)?;
    limits::message(&arguments.task, "task")?;
    let title = limits::title(&arguments.title)?;
    let criteria = arguments
        .criteria
        .as_deref()
        .map(args::criteria)
        .transpose()?
        .flatten();
    let model = arguments.model.as_deref().map(limits::model).transpose()?;
    let effort = arguments
        .effort
        .as_deref()
        .map(limits::effort_word)
        .transpose()?;
    let base = arguments.base.as_deref().map(limits::base).transpose()?;
    let work = GivenWork {
        kind: arguments.kind,
        size: arguments.size,
        platform: arguments.platform,
        areas: listed(arguments.areas),
        engine: arguments.engine,
        checks: listed(arguments.checks),
        estimate_minutes: arguments.estimate_minutes,
        no_conflict_with: listed(arguments.no_conflict_with),
        milestone: arguments.milestone,
    }
    .new_work()
    .map(work::checked)
    .transpose()?;
    let depends_on = args::dependencies(&arguments.depends_on, None)
        .and_then(|named| dependencies(team, caller, &named))?;
    let found = team_of(team, caller).await?;
    let role = role_for(&found, Some(&arguments.role))?;
    let member = match (arguments.account.as_deref(), arguments.agent.as_deref()) {
        (Some(account), None) => {
            member_named(team, role, account, Some(MemberKind::Account)).await?
        }
        (None, Some(agent)) => member_named(team, role, agent, Some(MemberKind::Agent)).await?,
        (Some(_), Some(_)) => return Err("name an account or an agent, not both".into()),
        (None, None) => {
            return Err(
                "name the member of the role to hand the task to (account or agent); the roles \
                 tool lists them, and create_tasks lets Claude Manager pick one"
                    .into(),
            );
        }
    };
    let name = role
        .members
        .iter()
        .find(|known| known.worker == member)
        .map_or_else(String::new, |known| known.name.clone());
    if let Some(wanted) = work.as_ref().and_then(|work| work.engine) {
        let runs = engine_of(team, &member).await?;
        if runs != wanted {
            return Err(format!(
                "{name} runs {}, not {}: leave engine out, or name a member that runs it",
                crate::teams::convert::word(&runs),
                crate::teams::convert::word(&wanted)
            ));
        }
    }
    check_model(team, &member, model.as_deref(), effort.as_deref()).await?;
    let task = TeamNewTask {
        title,
        task: arguments.task,
        role: Some(role.id.clone()),
        criteria,
        priority: Some(arguments.priority.unwrap_or_default()),
        risk: arguments.risk,
        eligibility: Some(pinned(&member)),
        depends_on,
        base,
        model,
        effort,
        timeout_minutes: None,
        work,
    };
    admit(team, caller).await?;
    let folder = folder_of(&found, None)?;
    let handed = team
        .hand_out(
            dispatch(caller),
            &folder,
            vec![NewRoleTask {
                task,
                worker: Some(member),
            }],
        )
        .await?;
    let handed = handed
        .first()
        .ok_or("Claude Manager could not queue the task")?;
    let names = Names::of(team, caller).await;
    let mut answer = outcomes::row(0, handed, &names);
    let mut note = if factory_running(team, caller).await? {
        format!(
            "It starts as soon as {name} has room in this role, in its own worktree and branch \
             of the repository from its HEAD (commit what it needs first). This conversation is \
             told when it finishes, fails or pauses, or {name} writes to you."
        )
    } else {
        PAUSED.to_owned()
    };
    if let Some(reminder) = matrix_reminder(team, caller, std::slice::from_ref(handed)).await {
        note.push(' ');
        note.push_str(&reminder);
    }
    answer["note"] = json!(note);
    Ok(answer)
}

/// What a 監工's tasks are handed out as: by its goal, reporting to the goal's conversation.
fn dispatch(caller: &Caller) -> Dispatch {
    let lead = caller.lead.as_ref();
    Dispatch {
        team: caller.team().unwrap_or_default().to_owned(),
        goal: lead.map(|lead| lead.goal.clone()),
        conversation: lead.map(|lead| lead.session.clone()),
        lead: Some(caller.leader),
        by: TeamSpeaker::Leader,
        spawned: None,
    }
}

const PAUSED: &str = "The team's factory is paused: these tasks start once the user switches \
    it on in Claude Manager.";

async fn team_of(team: &Team, caller: &Caller) -> Result<RoleTeam, String> {
    caller.admitted(team).await?;
    team.role_team(caller.team().unwrap_or_default())
        .await
        .ok_or_else(|| "this team was deleted, so its tasks are gone".to_owned())
}

/// The folder the tasks work in, on this computer: the one named (as Linux sees it), or the
/// team's first project folder. The team checks it is one of its folders.
fn folder_of(found: &RoleTeam, named: Option<&str>) -> Result<String, String> {
    match named.map(str::trim) {
        Some(path) => cm_instance::host_path(path)
            .map(|path| path.display().to_string())
            .ok_or_else(|| {
                format!(
                    "{} is not an absolute folder path",
                    stream::clean(path, 100)
                )
            }),
        None => found
            .folders
            .first()
            .filter(|folder| Path::new(folder).is_absolute())
            .cloned()
            .ok_or_else(|| {
                "the team has no project folders yet; the user adds them in the team's settings"
                    .to_owned()
            }),
    }
}

/// Pinned to `member`, as delegate hands it.
fn pinned(member: &TeamMemberRef) -> TeamEligibility {
    match member {
        TeamMemberRef::Account(account) => TeamEligibility {
            accounts: vec![*account],
            ..TeamEligibility::default()
        },
        TeamMemberRef::Agent(agent) => TeamEligibility {
            agents: vec![agent.clone()],
            ..TeamEligibility::default()
        },
    }
}

/// The model and effort `member` would run with must be ones it offers, when it says so.
async fn check_model(
    team: &Team,
    member: &TeamMemberRef,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    if model.is_none() && effort.is_none() {
        return Ok(());
    }
    match member {
        TeamMemberRef::Account(account) => match team.account_models(*account).await {
            Some((offered, _)) => models::check(&offered, model, effort),
            // Never read: its Claude Code checks the model name.
            None => effort.map(limits::effort).transpose().map(drop),
        },
        TeamMemberRef::Agent(agent) => {
            let Some((found, _)) = team
                .checked_agents(std::slice::from_ref(agent))
                .await
                .into_iter()
                .next()
            else {
                return Err("that agent is no longer on this computer".into());
            };
            let offered = team
                .models_of(found.kind, &found.program, false)
                .await
                .map_err(|problem| {
                    format!(
                        "Claude Manager could not read the models {} offers ({}); leave out \
                         model and effort to use its own",
                        found.name,
                        crate::team::agents::options::english(&problem)
                    )
                })?;
            models::check(&offered, model, effort)
        }
    }
}

/// Who may do a task that names no role with members, by id, among the members of the team's
/// roles but 監工; dispatch then keeps those of the role it goes to.
async fn in_team(
    team: &Team,
    found: &RoleTeam,
    named: &EligibilityArguments,
) -> Result<TeamEligibility, String> {
    args::check_eligibility(named)?;
    let roles: Vec<&cm_proto::TeamRole> = found
        .roles
        .iter()
        .filter(|role| role.id != LEAD_ROLE && !role.members.is_empty())
        .collect();
    let mut eligibility = TeamEligibility::default();
    for (names, kind) in [
        (&named.accounts, MemberKind::Account),
        (&named.agents, MemberKind::Agent),
    ] {
        for name in names {
            let mut member = None;
            for role in &roles {
                if let Ok(found) = member_named(team, role, name, Some(kind)).await {
                    member = Some(found);
                    break;
                }
            }
            match member {
                Some(TeamMemberRef::Account(account)) => {
                    if !eligibility.accounts.contains(&account) {
                        eligibility.accounts.push(account);
                    }
                }
                Some(TeamMemberRef::Agent(agent)) => {
                    if !eligibility.agents.contains(&agent) {
                        eligibility.agents.push(agent);
                    }
                }
                None => {
                    return Err(format!(
                        "{} is not a member of the team; the roles tool lists them",
                        stream::clean(name, 60)
                    ));
                }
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

/// The engine `member` runs: Claude for an account, its kind's for an agent.
async fn engine_of(team: &Team, member: &TeamMemberRef) -> Result<WorkerEngine, String> {
    match member {
        TeamMemberRef::Account(_) => Ok(WorkerEngine::Claude),
        TeamMemberRef::Agent(agent) => team
            .checked_agents(std::slice::from_ref(agent))
            .await
            .into_iter()
            .next()
            .map(|(found, _)| crate::teams::profiles::engine_of(found.kind))
            .ok_or_else(|| "that agent is no longer on this computer".to_owned()),
    }
}
