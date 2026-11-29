//! The agents the user registered: listing and checking them, adding, changing and removing
//! them (`team.agents`, `team.addAgent`, …), and which of them a main account may use.

use std::collections::HashSet;
use std::sync::PoisonError;

use cm_model::InstanceId;
use cm_proto::{
    ApiError, ErrorCode, Event, HostAgent, NewHostAgent, TeamSettings, UpdateHostAgent,
};
use jiff::Timestamp;

use super::catalog::Cli;
use super::check::Checked;
use super::{Agent, Problem, program};
use crate::team::Team;
use crate::team::board::Wish;
use crate::team::scheduler::plan::WorkerKey;

/// More agents than anyone registers.
const MAX_AGENTS: usize = 32;
const ID_CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

impl Team {
    async fn stored_agents(&self) -> Result<Vec<Agent>, ApiError> {
        let records = self.store.call(|store| store.list_host_agents()).await?;
        Ok(records.into_iter().filter_map(Agent::from_record).collect())
    }

    /// The agent as clients see it, with what its last check found.
    fn agent_view(&self, agent: &Agent) -> HostAgent {
        let problem = self
            .agent_problems
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&agent.id)
            .cloned()
            .flatten();
        HostAgent {
            id: agent.id.clone(),
            name: agent.name.clone(),
            kind: agent.kind,
            cli: agent.cli.map(Cli::view),
            program: agent.program.display().to_string(),
            args: agent.args.clone(),
            model: agent.model.clone(),
            effort: agent.effort.clone(),
            concurrency: agent.concurrency,
            version: agent.version.clone(),
            problem: problem.map(|problem| problem.text((self.language)())),
        }
    }

    /// Remembers a check and its version.
    async fn remember(&self, agent: &mut Agent, checked: Checked) {
        self.agent_problems
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(agent.id.clone(), checked.problem);
        if checked.version != agent.version {
            agent.version = checked.version;
            let (id, version) = (agent.id.clone(), agent.version.clone());
            let saved = self
                .store
                .call(move |store| store.set_host_agent_version(&id, version.as_deref()))
                .await;
            if let Err(error) = saved {
                tracing::warn!(code = %error.code, "could not keep an agent's version");
            }
        }
    }

    async fn publish_agents(&self) {
        if let Ok(agents) = self.stored_agents().await {
            let views = agents.iter().map(|agent| self.agent_view(agent)).collect();
            self.events.publish(Event::TeamAgents(views));
        }
    }

    /// `team.agents`: every agent, checked afresh.
    pub(crate) async fn agents(&self) -> Result<Vec<HostAgent>, ApiError> {
        let mut agents = self.stored_agents().await?;
        let checks =
            futures::future::join_all(agents.iter().map(|agent| self.computer.check_agent(agent)))
                .await;
        for (agent, checked) in agents.iter_mut().zip(checks) {
            self.remember(agent, checked).await;
        }
        Ok(agents.iter().map(|agent| self.agent_view(agent)).collect())
    }

    pub(crate) async fn detect_agents(&self) -> Vec<cm_proto::DetectedHostAgent> {
        self.computer.detect().await
    }
    pub(crate) async fn add_agent(&self, params: NewHostAgent) -> Result<HostAgent, ApiError> {
        let cli = program::cli(params.kind, params.cli.as_deref())
            .map_err(|reason| ApiError::invalid_request(reason).with_param("cli", "invalid"))?;
        let mut agent = checked(
            String::new(),
            params.kind,
            cli,
            Entered {
                name: params.name,
                program: params.program,
                args: params.args,
                model: params.model,
                effort: params.effort,
                concurrency: params.concurrency,
            },
        )
        .await?;
        let (used, count) = self
            .store
            .call(|store| {
                let used = store.host_agent_ids_in_use()?;
                Ok((used, store.list_host_agents()?.len()))
            })
            .await?;
        if count >= MAX_AGENTS {
            return Err(ApiError::invalid_request(format!(
                "at most {MAX_AGENTS} agents can be registered"
            )));
        }
        self.check_offered(&agent).await?;
        let used: HashSet<String> = used.into_iter().collect();
        agent.id = new_id(|id| used.contains(id))
            .ok_or_else(|| ApiError::internal("could not pick an agent id"))?;
        let checked = self.computer.check_agent(&agent).await;
        agent.version.clone_from(&checked.version);
        let record = agent.record(Timestamp::now());
        self.store
            .call(move |store| store.add_host_agent(&record))
            .await
            .map_err(name_taken)?;
        self.remember(&mut agent, checked).await;
        tracing::info!(agent = %agent.id, kind = agent.what(), "registered an agent on this computer");
        self.publish_agents().await;
        Ok(self.agent_view(&agent))
    }

    pub(crate) async fn update_agent(
        &self,
        params: UpdateHostAgent,
    ) -> Result<HostAgent, ApiError> {
        let id = params.agent.clone();
        let stored = self.stored_agent(&id).await?;
        let mut agent = checked(
            stored.id.clone(),
            stored.kind,
            stored.cli,
            Entered {
                name: params.name,
                program: params.program,
                args: params.args,
                model: params.model,
                effort: params.effort,
                concurrency: params.concurrency,
            },
        )
        .await?;
        agent.version.clone_from(&stored.version);
        self.check_offered(&agent).await?;
        let checked = self.computer.check_agent(&agent).await;
        agent.version.clone_from(&checked.version);
        let record = agent.record(Timestamp::now());
        self.store
            .call(move |store| store.update_host_agent(&record))
            .await
            .map_err(name_taken)?;
        self.remember(&mut agent, checked).await;
        self.publish_agents().await;
        Ok(self.agent_view(&agent))
    }

    /// Refused while one of its tasks runs; main accounts stop listing it, and its finished
    /// and paused tasks stay.
    pub(crate) async fn remove_agent(&self, id: &str) -> Result<(), ApiError> {
        self.stored_agent(id).await?;
        if self.board().active_for_agent(id) > 0 {
            return Err(ApiError::invalid_request(
                "the agent is working on a task; pause, cancel or wait for it first",
            )
            .with_param("agent", id));
        }
        let owned = id.to_owned();
        let leaders = self
            .store
            .call(move |store| store.remove_host_agent(&owned))
            .await?;
        self.agent_problems
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        // A task started meanwhile stops at once: its agent is gone.
        for entry in self.board().entries() {
            if entry.job.agent.as_deref() == Some(id)
                && let Some(wish) = &entry.wish
            {
                wish.send_replace(Wish::Cancel);
            }
        }
        for leader in leaders {
            if let Ok(settings) = self.settings(leader).await {
                self.events.publish(Event::TeamChanged(TeamSettings {
                    instance: settings.instance,
                    enabled: settings.enabled,
                    helpers: settings.helpers,
                    agents: settings.agents,
                    factory_running: settings.factory_running,
                }));
            }
        }
        tracing::info!(agent = id, "removed an agent on this computer");
        self.publish_agents().await;
        Ok(())
    }

    /// After a reset removed every agent.
    pub(crate) async fn agents_erased(&self) {
        self.agent_problems
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.publish_agents().await;
    }

    /// `team.checkAgent`: `--version` again. A person checked it, so when it can run, the rest
    /// its last runs left (a usage limit, failed starts) ends and the next task tries it.
    pub(crate) async fn check_agent(&self, id: &str) -> Result<HostAgent, ApiError> {
        let mut agent = self.stored_agent(id).await?;
        let checked = self.computer.check_agent(&agent).await;
        let can_run = checked.problem.is_none();
        self.remember(&mut agent, checked).await;
        self.publish_agents().await;
        if can_run {
            self.end_rest(&WorkerKey::Agent(agent.id.clone())).await;
        }
        Ok(self.agent_view(&agent))
    }

    /// A model and an effort the user picked must be ones the agent itself offers; when its
    /// list cannot be read, only its own defaults (both empty) are accepted.
    async fn check_offered(&self, agent: &Agent) -> Result<(), ApiError> {
        if agent.model.is_none() && agent.effort.is_none() {
            return Ok(());
        }
        let models = self
            .models_of(agent.kind, &agent.program, false)
            .await
            .map_err(|problem| {
                ApiError::invalid_request(format!(
                    "Claude Manager could not read the models this agent offers ({}); leave \
                     the model and effort empty to use its own, or try again",
                    super::options::english(&problem)
                ))
            })?;
        crate::team::models::check(&models, agent.model.as_deref(), agent.effort.as_deref())
            .map_err(ApiError::invalid_request)
    }

    async fn stored_agent(&self, id: &str) -> Result<Agent, ApiError> {
        let owned = id.to_owned();
        self.store
            .call(move |store| store.host_agent(&owned))
            .await?
            .and_then(Agent::from_record)
            .ok_or_else(|| ApiError::not_found("agent", crate::team::stream::clean(id, 40)))
    }

    /// One of the agents `leader` may hand tasks to, by name (any ASCII case) or id, and
    /// able to run now.
    pub(in crate::team) async fn permitted_agent(
        &self,
        leader: InstanceId,
        reference: &str,
    ) -> Result<Agent, String> {
        if reference.len() > 200 {
            return Err("agent is too long".into());
        }
        let settings = self.settings(leader).await?;
        let agents = self
            .stored_agents()
            .await
            .map_err(|_| "Claude Manager could not read its agents".to_owned())?;
        let agent = agents
            .into_iter()
            .filter(|agent| settings.agents.contains(&agent.id))
            .find(|agent| agent.id == reference || agent.name.eq_ignore_ascii_case(reference))
            .ok_or_else(|| {
                format!(
                    "{} is not one of the agents this account may hand tasks to; the helpers tool lists them",
                    crate::team::stream::clean(reference, 60)
                )
            })?;
        let program = agent.program.clone();
        let problem = tokio::task::spawn_blocking(move || program::problem(&program))
            .await
            .unwrap_or(Some(Problem::NotFound));
        match problem {
            Some(problem) if problem.is_blocking() => Err(format!(
                "{} cannot run now: {}",
                agent.name,
                problem.text(cm_model::Language::En)
            )),
            _ => Ok(agent),
        }
    }

    /// The agents `leader` may use, with whether each can run now, for the `helpers` tool.
    pub(in crate::team) async fn listed_agents(
        &self,
        leader: InstanceId,
    ) -> Vec<(Agent, Option<Problem>)> {
        let Ok(settings) = self.settings(leader).await else {
            return Vec::new();
        };
        self.checked_agents(&settings.agents).await
    }

    /// The registered agents among `ids`, in that order, each with what blocks it if
    /// anything: its program missing, or what its last check found.
    pub(in crate::team) async fn checked_agents(
        &self,
        ids: &[String],
    ) -> Vec<(Agent, Option<Problem>)> {
        let Ok(agents) = self.stored_agents().await else {
            return Vec::new();
        };
        let mut listed = Vec::new();
        for id in ids {
            let Some(agent) = agents.iter().find(|agent| agent.id == *id) else {
                continue;
            };
            let program = agent.program.clone();
            let missing = tokio::task::spawn_blocking(move || program::problem(&program))
                .await
                .unwrap_or(Some(Problem::NotFound));
            let checked = self
                .agent_problems
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(id)
                .cloned()
                .flatten();
            listed.push((agent.clone(), missing.or(checked)));
        }
        listed
    }
}

/// What the user entered for an agent.
struct Entered {
    name: String,
    program: String,
    args: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    concurrency: u32,
}

/// An agent from what the user entered, checked; the program must exist and run. Blocking
/// work happens off the async threads.
async fn checked(
    id: String,
    kind: cm_proto::HostAgentKind,
    cli: Option<&'static Cli>,
    entered: Entered,
) -> Result<Agent, ApiError> {
    let name = program::name(&entered.name).map_err(ApiError::invalid_request)?;
    let args = program::args(kind, entered.args).map_err(ApiError::invalid_request)?;
    let model = program::model(kind, entered.model).map_err(ApiError::invalid_request)?;
    let effort = program::effort(kind, entered.effort).map_err(ApiError::invalid_request)?;
    let concurrency =
        program::concurrency(entered.concurrency).map_err(ApiError::invalid_request)?;
    let text = entered.program;
    let program = tokio::task::spawn_blocking(move || program::program(&text))
        .await
        .map_err(|_| ApiError::internal("the program could not be checked"))?
        .map_err(|reason| ApiError::invalid_request(reason).with_param("program", "invalid"))?;
    Ok(Agent {
        id,
        name,
        kind,
        cli,
        program,
        args,
        model,
        effort,
        concurrency,
        version: None,
    })
}

fn name_taken(error: ApiError) -> ApiError {
    if error.code == ErrorCode::NameTaken {
        ApiError::invalid_request("another agent already has that name")
    } else {
        error
    }
}

/// `a` and four lowercase letters or digits, not `is_taken`.
fn new_id(is_taken: impl Fn(&str) -> bool) -> Option<String> {
    (0..64).find_map(|_| {
        let mut random = [0u8; 4];
        getrandom::fill(&mut random).ok()?;
        let id: String =
            std::iter::once('a')
                .chain(random.iter().map(|byte| {
                    char::from(ID_CHARACTERS[usize::from(*byte) % ID_CHARACTERS.len()])
                }))
                .collect();
        (!is_taken(&id)).then_some(id)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_a_and_four_characters_never_reused() {
        let id = new_id(|_| false).unwrap();
        assert_eq!(id.len(), 5);
        assert!(id.starts_with('a'));
        assert!(new_id(|_| true).is_none());
    }
}
