//! The agents the user registered: listing and checking them, adding, changing and removing
//! them (`team.agents`, `team.addAgent`, …).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::PoisonError;

use cm_proto::{ApiError, ErrorCode, Event, HostAgent, NewHostAgent, UpdateHostAgent};
use jiff::Timestamp;

use super::catalog::Cli;
use super::check::Checked;
use super::options::Asked;
use super::{Agent, program};
use crate::team::Team;

/// More agents than anyone registers.
const MAX_AGENTS: usize = 32;
const MAX_HOME_BYTES: usize = 4096;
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
            codex_home: agent
                .codex_home
                .as_ref()
                .map(|home| home.display().to_string()),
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
                codex_home: params.codex_home,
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
                codex_home: params.codex_home,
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

    /// The crew hears of it from `team.agents`.
    pub(crate) async fn remove_agent(&self, id: &str) -> Result<(), ApiError> {
        self.stored_agent(id).await?;
        let owned = id.to_owned();
        self.store
            .call(move |store| store.remove_host_agent(&owned))
            .await?;
        self.agent_problems
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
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
            self.lift_agent_limit(&agent.id);
        }
        Ok(self.agent_view(&agent))
    }

    /// A model and an effort the user picked must be ones the agent itself offers; when its
    /// list cannot be read, only its own defaults (both empty) are accepted. A catalog CLI may
    /// have none, and takes models that its list does not name, so what is typed for one only
    /// has to be well formed: the CLI says what it does not have.
    async fn check_offered(&self, agent: &Agent) -> Result<(), ApiError> {
        if let Some(cli) = agent.cli {
            if let Some(effort) = &agent.effort {
                cli.checked_effort_with(effort, agent.model.is_some())
                    .map_err(ApiError::invalid_request)?;
            }
            return Ok(());
        }
        if agent.model.is_none() && agent.effort.is_none() {
            return Ok(());
        }
        let models = self
            .models_of(Asked::of(agent), false)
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
}

/// What the user entered for an agent.
struct Entered {
    name: String,
    program: String,
    args: Vec<String>,
    model: Option<String>,
    effort: Option<String>,
    concurrency: u32,
    codex_home: Option<String>,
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
    let model = program::model(kind, cli, entered.model).map_err(ApiError::invalid_request)?;
    let effort = program::effort(kind, cli, entered.effort).map_err(ApiError::invalid_request)?;
    let concurrency =
        program::concurrency(entered.concurrency).map_err(ApiError::invalid_request)?;
    let codex_home = codex_home(kind, entered.codex_home)?;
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
        codex_home,
    })
}

/// An absolute folder for a Codex agent; empty is none.
pub(super) fn codex_home(
    kind: cm_proto::HostAgentKind,
    entered: Option<String>,
) -> Result<Option<PathBuf>, ApiError> {
    let refused =
        |reason: &str| ApiError::invalid_request(reason).with_param("codexHome", "invalid");
    let Some(text) = entered
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
    else {
        return Ok(None);
    };
    if kind != cm_proto::HostAgentKind::Codex {
        return Err(refused("only a Codex agent has a Codex home"));
    }
    let path = PathBuf::from(&text);
    if text.len() > MAX_HOME_BYTES || text.chars().any(char::is_control) || !path.is_absolute() {
        return Err(refused("the Codex home must be an absolute folder path"));
    }
    Ok(Some(path))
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
