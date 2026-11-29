//! 監工's `roles` (in place of an account's `helpers`): the team's roles but 監工, each with
//! what it does, its members as the scheduler sees them, and whether it can take a task now.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use cm_model::Language;
use cm_proto::{
    ProfileClass, TeamDispatchPolicy, TeamMember, TeamMemberRef, TeamOutcomeStat,
    TeamProfileCustom, TeamQuotaReading, TeamQuotaWindow, TeamRole, TeamWorkerState,
    TeamWorkerView, WorkerEngine,
};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::team::Team;
use crate::team::agents::{Agent, Problem};
use crate::team::delegate::Caller;
use crate::team::models;
use crate::team::roles::duty;
use crate::team::scheduler::plan::WorkerKey;
use crate::team::tools::args::{NoArguments, parse};
use crate::teams::convert::word;
use crate::teams::profiles::{self, WorkerFacts};

/// How much of a role's duty `roles` shows.
const DUTY_CHARS: usize = 240;

pub(super) async fn roles(
    team: &Arc<Team>,
    caller: &Caller,
    arguments: Value,
) -> Result<Value, String> {
    let NoArguments {} = parse(arguments)?;
    caller.admitted(team).await?;
    let found = team
        .role_team(caller.team().unwrap_or_default())
        .await
        .ok_or("this team was deleted, so its tasks are gone")?;
    let views: HashMap<TeamMemberRef, TeamWorkerView> = team
        .worker_views()
        .await
        .into_iter()
        .map(|view| (view.worker.clone(), view))
        .collect();
    let offered = Offered::read(team, &found).await;
    let known: HashMap<TeamMemberRef, (WorkerFacts, Option<TeamProfileCustom>)> =
        profiles::known(&team.store)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|(facts, custom)| (facts.worker.clone(), (facts, custom)))
            .collect();
    let members: BTreeSet<TeamMemberRef> = found
        .roles
        .iter()
        .flat_map(|role| role.members.iter().map(|member| member.worker.clone()))
        .collect();
    let records = crate::teams::outcomes::read(&team.store, Some(&members), Timestamp::now())
        .await
        .unwrap_or_default();
    let roles: Vec<Value> = found
        .roles
        .iter()
        .filter(|role| role.id != cm_proto::LEAD_ROLE)
        .map(|role| {
            let mut shown = shown_role(team, &found.id, role, &views, &offered);
            add_dispatch(&mut shown, role, &views, &known, &records);
            shown
        })
        .collect();
    Ok(json!({
        "factory": if found.factory_running { "running" } else { "paused" },
        "dispatch": dispatch(&found.dispatch),
        "roles": roles,
    }))
}

/// How the team dispatches, as 監工 needs it: what it may do itself, and whether a role may
/// lend a member.
fn dispatch(policy: &TeamDispatchPolicy) -> Value {
    let mut shown = json!({
        "cost": word(&policy.cost),
        "allowBorrowing": policy.allow_borrowing,
        "leadDoesSmall": policy.lead_does_small,
        "leadMaxMinutes": policy.lead_max_minutes,
    });
    if let Some(cap) = policy.max_running {
        shown["maxRunning"] = json!(cap);
    }
    if let Some(hours) = policy.daily_run_hours {
        shown["dailyRunHours"] = json!(hours);
    }
    if let Some(tasks) = policy.goal_max_tasks {
        shown["goalMaxTasks"] = json!(tasks);
    }
    shown
}

/// The kinds a role covers, and each member's profile, record and usage left as dispatch
/// scores them.
fn add_dispatch(
    shown: &mut Value,
    role: &TeamRole,
    views: &HashMap<TeamMemberRef, TeamWorkerView>,
    known: &HashMap<TeamMemberRef, (WorkerFacts, Option<TeamProfileCustom>)>,
    records: &[TeamOutcomeStat],
) {
    shown["kinds"] = json!(role.kinds.iter().map(word).collect::<Vec<_>>());
    let Some(members) = shown.get_mut("members").and_then(Value::as_array_mut) else {
        return;
    };
    for (member, shown) in role.members.iter().zip(members) {
        if let Some((facts, custom)) = known.get(&member.worker) {
            let model = assignment_model(role, member, facts);
            let profile = profiles::effective(facts, model, custom.as_ref());
            shown["profile"] = json!({
                "engine": word(&profile.engine),
                "class": word(&profile.class),
                "strengths": profile.strengths.iter().map(word).collect::<Vec<_>>(),
                "cost": word(&profile.cost),
                "platforms": profile.platforms.iter().map(word).collect::<Vec<_>>(),
            });
            let record = record(records, &member.worker, profile.class);
            if !record.is_empty() {
                shown["record"] = json!(record);
            }
        }
        if let Some(quota) = views
            .get(&member.worker)
            .and_then(|view| view.quota.as_ref())
        {
            shown["quota"] = json!({
                "leftPercent": quota.left_percent,
                "basis": word(&quota.basis),
            });
        }
    }
}

/// What `worker` did with the model class it runs in this role, by kind, where it has done
/// enough for it to count (`docs/team-dispatch.md`〈成績〉): accepted at the first review, of
/// how many tasks.
fn record(records: &[TeamOutcomeStat], worker: &TeamMemberRef, class: ProfileClass) -> Vec<Value> {
    records
        .iter()
        .filter(|stat| stat.worker == *worker && stat.class == class)
        .filter(|stat| stat.capability.is_some())
        .map(|stat| {
            json!({
                "kind": word(&stat.kind),
                "firstPassPercent": stat.first_pass_percent,
                "tasks": stat.tasks,
            })
        })
        .collect()
}

/// The model `member` runs in `role` when a task names none: its own in the role, else the
/// role's for Claude Code, else its own default (`roles::choice::resolve`).
fn assignment_model<'a>(
    role: &'a TeamRole,
    member: &'a TeamMember,
    facts: &WorkerFacts,
) -> Option<&'a str> {
    member.model.as_deref().or_else(|| {
        (facts.engine == WorkerEngine::Claude)
            .then_some(role.model.as_deref())
            .flatten()
    })
}

/// Beside a member whose model or effort the user set in the role.
const SET_BY_USER: &str = "set by the user for this member in this role: its runs use this \
    model and effort whatever a task names";

/// The models the members offer: accounts as their Claude Code last said, agents as they
/// say now (from the last five minutes).
struct Offered {
    accounts: HashMap<cm_model::InstanceId, Value>,
    agents: HashMap<String, AgentOffer>,
}

/// An agent member, what blocks it if anything, and its models or why they are unknown.
struct AgentOffer {
    agent: Agent,
    problem: Option<Problem>,
    models: Result<Value, String>,
}

impl Offered {
    async fn read(team: &Arc<Team>, found: &cm_proto::Team) -> Self {
        let mut accounts = Vec::new();
        let mut agents = Vec::new();
        for member in found.roles.iter().flat_map(|role| &role.members) {
            match &member.worker {
                TeamMemberRef::Account(account) if !accounts.contains(account) => {
                    accounts.push(*account);
                }
                TeamMemberRef::Agent(agent) if !agents.contains(agent) => {
                    agents.push(agent.clone());
                }
                TeamMemberRef::Account(_) | TeamMemberRef::Agent(_) => {}
            }
        }
        let folders = team
            .store
            .call(|store| store.list_folders())
            .await
            .unwrap_or_default();
        let mut listed = HashMap::new();
        for account in accounts {
            let known = team.account_models(account).await;
            if let Some((models, _)) = &known {
                listed.insert(account, models::listed(models));
            }
            // Its Linux is asked in a folder shared with it; the answer is there next time.
            if let Some(shared) = folders
                .iter()
                .find(|folder| folder.instances.contains(&account))
            {
                let read_at = known.map(|(_, read_at)| read_at);
                team.refresh_account_models(account, PathBuf::from(&shared.folder.path), read_at);
            }
        }
        let checked = team.checked_agents(&agents).await;
        let models = futures::future::join_all(
            checked
                .iter()
                .map(|(agent, _)| team.models_of(agent.kind, &agent.program, false)),
        )
        .await;
        let agents = checked
            .into_iter()
            .zip(models)
            .map(|((agent, problem), models)| {
                let models = models
                    .map(|models| models::listed(&models))
                    .map_err(|why| why.text(Language::En));
                (
                    agent.id.clone(),
                    AgentOffer {
                        agent,
                        problem,
                        models,
                    },
                )
            })
            .collect();
        Self {
            accounts: listed,
            agents,
        }
    }
}

fn shown_role(
    team: &Team,
    team_id: &str,
    role: &TeamRole,
    views: &HashMap<TeamMemberRef, TeamWorkerView>,
    offered: &Offered,
) -> Value {
    let mut can_take = false;
    let mut back: Option<(Timestamp, String)> = None;
    let mut members = Vec::with_capacity(role.members.len());
    for member in &role.members {
        let running =
            team.board()
                .assignment_running(team_id, &role.id, &WorkerKey::from(&member.worker));
        let mut shown = json!({
            "name": member.name,
            "concurrency": member.concurrency,
            "running": running,
        });
        if let Some(model) = &member.model {
            shown["model"] = json!(model);
        }
        if let Some(effort) = &member.effort {
            shown["effort"] = json!(effort);
        }
        if member.model.is_some() || member.effort.is_some() {
            shown["choiceNote"] = json!(SET_BY_USER);
        }
        if let Some(view) = views.get(&member.worker) {
            shown["state"] = json!(view.state);
            if let Some(until) = view.until {
                shown["until"] = json!(until);
            }
            if let Some(problem) = &view.problem {
                shown["problem"] = json!(problem);
            }
            if let Some(usage) = usage(&view.windows) {
                shown["usage"] = usage;
            }
            let has_room = usize::try_from(member.concurrency).is_ok_and(|room| running < room)
                && view.limit.is_none_or(|limit| {
                    usize::try_from(limit).is_ok_and(|limit| view.running.len() < limit)
                });
            if has_room
                && matches!(
                    view.state,
                    TeamWorkerState::Available | TeamWorkerState::Working
                )
            {
                can_take = true;
            }
            if let Some(until) = view.until
                && back.as_ref().is_none_or(|(first, _)| until < *first)
            {
                back = Some((until, member.name.clone()));
            }
        }
        match &member.worker {
            TeamMemberRef::Account(account) => {
                shown["type"] = json!("account");
                if let Some(models) = offered.accounts.get(account) {
                    shown["models"] = models.clone();
                }
            }
            TeamMemberRef::Agent(agent) => {
                shown["type"] = json!("agent");
                if let Some(AgentOffer {
                    agent: found,
                    problem,
                    models,
                }) = offered.agents.get(agent)
                {
                    shown["kind"] = json!(found.what());
                    if let Some(version) = &found.version {
                        shown["version"] = json!(version);
                    }
                    if let Some(model) = team.default_model(found) {
                        shown["defaultModel"] = json!(model);
                    }
                    if let Some(effort) = &found.effort {
                        shown["defaultEffort"] = json!(effort);
                    }
                    match models {
                        Ok(models) => shown["models"] = models.clone(),
                        Err(why) => shown["modelsProblem"] = json!(why),
                    }
                    if let Some(problem) = problem
                        && shown.get("problem").is_none()
                    {
                        shown["problem"] = json!(problem.text(Language::En));
                    }
                }
            }
        }
        members.push(shown);
    }
    let mut shown = json!({
        "id": role.id,
        "name": duty::role_name(role),
        "members": members,
        "canTakeNow": can_take,
    });
    if let Some(duty) = duty::role_duty(role) {
        shown["duty"] = json!(summary(&duty));
    }
    if let Some(model) = &role.model {
        shown["model"] = json!(model);
    }
    if let Some(effort) = &role.effort {
        shown["effort"] = json!(effort);
    }
    if role.members.is_empty() {
        shown["note"] = json!("no members yet: it takes no task until the user adds some");
    } else if !can_take && let Some((until, name)) = back {
        shown["nextFreeAt"] = json!(until);
        shown["nextFree"] = json!(name);
    }
    shown
}

/// An account's usage windows as its Claude Code last said them.
fn usage(windows: &[TeamQuotaReading]) -> Option<Value> {
    if windows.is_empty() {
        return None;
    }
    let mut usage = json!({});
    for reading in windows {
        let key = match reading.window {
            TeamQuotaWindow::FiveHour => "fiveHour",
            TeamQuotaWindow::Weekly => "weekly",
        };
        let mut said = json!({ "usedPercent": reading.used_percent });
        if let Some(resets_at) = reading.resets_at {
            said["resetsAt"] = json!(resets_at);
        }
        if reading.is_limited {
            said["limited"] = json!(true);
        }
        usage[key] = said;
    }
    Some(usage)
}

/// The duty's first sentences, up to [`DUTY_CHARS`].
fn summary(duty: &str) -> String {
    let duty = duty.trim();
    if duty.chars().count() <= DUTY_CHARS {
        return duty.to_owned();
    }
    let cut: String = duty.chars().take(DUTY_CHARS).collect();
    match cut.rfind(". ") {
        Some(end) => cut[..=end].to_owned(),
        None => format!("{cut}…"),
    }
}

#[cfg(test)]
mod tests {
    use super::summary;

    #[test]
    fn a_long_duty_is_cut_at_a_sentence() {
        assert_eq!(summary("  Short.  "), "Short.");
        let long = format!("First part. {}", "word ".repeat(80));
        assert_eq!(summary(&long), "First part.");
        let unbroken = "x".repeat(300);
        assert_eq!(summary(&unbroken).chars().count(), 241);
    }
}
