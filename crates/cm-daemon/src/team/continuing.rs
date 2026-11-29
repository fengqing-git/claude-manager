//! Whether a task may go on (`resume`, `reply`, `team.resume`, `team.reply`): the main
//! account still lists its helper and has collaboration on, and the repository is still
//! shared and can be changed where git runs for it, or can be given to the helper account as
//! the task goes on (`share`).

use super::Team;
use super::agents::{Agent, Problem};
use super::folders::{check_leader_writes, shared_folder};
use super::jobs::{Refusal, refused};
use super::limits::{self, Limit};

impl Team {
    /// Returns how many tasks the helper takes at once.
    pub(super) async fn may_continue(&self, id: &str) -> Result<Limit, Refusal> {
        let (leader, helper, agent, repository, name) = {
            let board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            if entry.job.cleaned {
                return Err(refused(
                    "the task's worktree was removed, so it cannot continue",
                ));
            }
            if entry.is_cleaning {
                return Err(refused(super::clean::CLEANING));
            }
            (
                entry.job.leader,
                entry.job.helper,
                entry.job.agent.clone(),
                entry.repository(),
                entry.job.helper_name.clone(),
            )
        };
        let wanted = agent.clone();
        let read = self
            .store
            .call(move |store| {
                let helper = helper.map(|helper| store.instance(helper)).transpose()?;
                let agent = wanted
                    .as_deref()
                    .map(|agent| store.host_agent(agent))
                    .transpose()?;
                Ok((
                    store.team_settings(leader)?,
                    store.list_folders()?,
                    store.instance(leader)?,
                    helper.flatten(),
                    agent.flatten().and_then(Agent::from_record),
                ))
            })
            .await;
        let Ok((settings, folders, leader_found, helper_found, agent_found)) = read else {
            return Err(refused("Claude Manager could not read its settings"));
        };
        let leader_name = leader_found.map_or_else(
            || leader.to_string(),
            |found| found.name.as_str().to_owned(),
        );
        let helper_limit =
            limits::per_helper(helper_found.as_ref().and_then(|found| found.task_limit));
        let helper_name = helper_found.map_or(name, |found| found.name.as_str().to_owned());
        let is_listed = match (helper, &agent) {
            (Some(helper), _) => settings.helpers.contains(&helper),
            (None, Some(agent)) => settings.agents.contains(agent),
            (None, None) => false,
        };
        if !settings.enabled || !is_listed {
            return Err(Refusal::NotNow(format!(
                "{leader_name} may no longer hand tasks to {helper_name}"
            )));
        }
        let folder = repository
            .as_deref()
            .and_then(|repository| shared_folder(repository, &folders, leader))
            .ok_or_else(|| {
                Refusal::NotNow(format!(
                    "the task's repository is no longer in a folder shared with {leader_name}"
                ))
            })?;
        let Some(helper) = helper else {
            check_leader_writes(folder, leader).map_err(Refusal::NotNow)?;
            return agent_may_run(agent_found, &helper_name).await;
        };
        self.check_shareable(folder, helper, &helper_name)
            .await
            .map_err(Refusal::NotNow)?;
        Ok(helper_limit)
    }
}

/// The agent is still registered and its program can run.
async fn agent_may_run(agent: Option<Agent>, name: &str) -> Result<Limit, Refusal> {
    let agent =
        agent.ok_or_else(|| Refusal::NotNow(format!("{name} was removed from Claude Manager")))?;
    let program = agent.program.clone();
    let problem = tokio::task::spawn_blocking(move || super::agents::program_problem(&program))
        .await
        .unwrap_or(Some(Problem::NotFound));
    if let Some(problem) = problem.filter(Problem::is_blocking) {
        return Err(Refusal::NotNow(format!(
            "{} cannot run now: {}",
            agent.name,
            problem.text(cm_model::Language::En)
        )));
    }
    Ok(Limit::Role(agent.concurrency as usize))
}
