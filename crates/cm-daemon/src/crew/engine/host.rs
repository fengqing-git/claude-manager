//! What a worker on this computer runs with: its record, its program, the user's login
//! environment, and the pictures of a message as files it can open.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::{CrewProblem, HostAgentKind};

use super::{End, Picture, RunSpec, ends};
use crate::store_handle::StoreHandle;
use crate::team::Computer;
use crate::team::agents::process::Launch;
use crate::team::agents::{Agent, catalog, program_problem};
use crate::team::linux::Process;
use crate::team::live::attach;
use crate::team::live::images::Image;

pub(super) struct Host {
    store: StoreHandle,
    pub(super) computer: Arc<Computer>,
    /// The kinds of the agents read so far, by id.
    kinds: Mutex<std::collections::HashMap<String, HostAgentKind>>,
}

impl Host {
    pub(super) fn new(store: StoreHandle, computer: Arc<Computer>) -> Self {
        Self {
            store,
            computer,
            kinds: Mutex::default(),
        }
    }

    /// Reads the agents, for [`Host::kind`].
    pub(super) async fn refresh(&self) -> Result<Vec<Agent>, String> {
        let records = self
            .store
            .call(|store| store.list_host_agents())
            .await
            .map_err(|error| error.message)?;
        let agents: Vec<Agent> = records.into_iter().filter_map(Agent::from_record).collect();
        let kinds = agents
            .iter()
            .map(|agent| (agent.id.clone(), agent.kind))
            .collect();
        *self.kinds.lock().unwrap_or_else(PoisonError::into_inner) = kinds;
        Ok(agents)
    }

    /// The kind of agent `id`, as last read.
    pub(super) fn kind(&self, id: &str) -> Option<HostAgentKind> {
        self.kinds
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .copied()
    }

    /// The agent `id`, whose program is there to run.
    pub(super) async fn agent(&self, id: &str) -> Result<Agent, End> {
        let agents = self
            .refresh()
            .await
            .map_err(|detail| End::CannotStart { detail })?;
        let agent = agents
            .into_iter()
            .find(|agent| agent.id == id)
            .ok_or(End::Unavailable {
                problem: CrewProblem::ProgramMissing,
                detail: "the agent is no longer set up on this computer".into(),
            })?;
        let program = agent.program.clone();
        let problem = tokio::task::spawn_blocking(move || program_problem(&program))
            .await
            .unwrap_or_default();
        match problem {
            Some(problem) => Err(End::Unavailable {
                problem: CrewProblem::ProgramMissing,
                detail: problem.text(cm_model::Language::En),
            }),
            None => Ok(agent),
        }
    }

    /// Starts the program of `agent` in the run's worktree.
    pub(super) async fn start(
        &self,
        agent: &Agent,
        spec: &RunSpec,
        args: Vec<String>,
    ) -> Result<Process, End> {
        let worktree = spec.worktree.clone();
        let is_there = tokio::task::spawn_blocking(move || {
            // Not where a link a member put there leads.
            crate::crew::git::is_plain(&worktree) && worktree.is_dir()
        })
        .await
        .unwrap_or(false);
        if !is_there {
            return Err(End::CannotStart {
                detail: "the task's worktree is missing".into(),
            });
        }
        let mut env = self
            .computer
            .environment_of(agent.codex_home.as_deref())
            .await;
        let own: Vec<(&str, &str)> = spec
            .env
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        catalog::set_variables(&mut env, &own);
        if let Some(cli) = agent.cli {
            let choice = agent.choice(spec.model.as_deref(), spec.effort.as_deref());
            cli.environment(&mut env, &spec.worktree, choice);
        }
        let launch = Launch {
            program: agent.program.clone(),
            args,
            env,
            cwd: cm_platform::without_verbatim_prefix(&spec.worktree),
        };
        self.computer
            .spawn(&launch)
            .map_err(|error| ends::of_start(&error.to_string()))
    }

    /// Claude Manager's own `cm`, which serves a run its `task` tools.
    pub(super) fn cm(&self) -> Option<String> {
        self.computer.cm().map(|cm| {
            cm_platform::without_verbatim_prefix(cm)
                .display()
                .to_string()
        })
    }
}

/// A picture as the drivers of `team` take images.
pub(super) fn image(picture: &Picture) -> Image {
    let (media_type, extension) = match picture.media_type.as_str() {
        "image/jpeg" => ("image/jpeg", "jpg"),
        "image/gif" => ("image/gif", "gif"),
        "image/webp" => ("image/webp", "webp"),
        _ => ("image/png", "png"),
    };
    Image {
        media_type,
        extension,
        bytes: Arc::new(picture.data.to_vec()),
        view: picture.view.clone(),
    }
}

/// Saves `images` of message `id` in the worktree; their paths as a program there sees them.
/// Images that cannot be saved are left out, with a warning in the log.
pub(super) async fn save_images(worktree: &Path, id: &str, images: Vec<Image>) -> Vec<String> {
    if images.is_empty() {
        return Vec::new();
    }
    let worktree: PathBuf = worktree.to_owned();
    let name: String = id
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        .take(64)
        .collect();
    let saved = tokio::task::spawn_blocking(move || {
        let images: Vec<&Image> = images.iter().collect();
        attach::save(&worktree, &name, &images)
    })
    .await;
    match saved {
        Ok(Ok(paths)) => paths
            .iter()
            .map(|path| {
                cm_platform::without_verbatim_prefix(path)
                    .display()
                    .to_string()
            })
            .collect(),
        Ok(Err(error)) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not save a message's images in the worktree");
            Vec::new()
        }
        Err(_) => Vec::new(),
    }
}
