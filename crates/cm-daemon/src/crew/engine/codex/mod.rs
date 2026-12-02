//! Codex over `codex app-server`: one thread for the whole run, whose turns are started, steered
//! while they run and interrupted, with the person's own sign-in. A Codex whose app server does
//! not get going is run by `codex exec` instead (`program`), and so is that version of it from
//! then on.

mod items;
mod open;
mod requests;
mod rpc;
mod run;
#[cfg(test)]
#[cfg(unix)]
mod tests;
#[cfg(test)]
#[cfg(unix)]
mod tests_real;

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use tokio::sync::mpsc;

use self::open::{Failed, Opening, tier_of};
use self::run::Run;
use super::host::Host;
use super::{End, Input, Output, RunSpec, Start, program};
use crate::team::agents::Agent;

/// A program as it was: another version of it is another one.
type Version = (PathBuf, Option<u64>, Option<std::time::SystemTime>);

/// The Codex programs whose app server did not get going.
#[derive(Default)]
pub(super) struct Fallbacks {
    versions: Mutex<HashSet<Version>>,
    /// The agents that run by `codex exec`, for [`Fallbacks::is_live`].
    agents: Mutex<HashSet<String>>,
}

impl Fallbacks {
    /// Whether agent `id`, a Codex, reads messages while it works.
    pub(super) fn is_live(&self, id: &str) -> bool {
        !lock(&self.agents).contains(id)
    }

    fn knows(&self, version: &Version) -> bool {
        lock(&self.versions).contains(version)
    }

    fn remember(&self, agent: &str, version: Option<Version>) {
        lock(&self.versions).extend(version);
        lock(&self.agents).insert(agent.to_owned());
    }

    fn forget(&self, agent: &str) {
        lock(&self.agents).remove(agent);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn version(program: &Path) -> Version {
    let path = program.to_owned();
    tokio::task::spawn_blocking(move || {
        let real = std::fs::canonicalize(&path).unwrap_or(path);
        let metadata = std::fs::metadata(&real).ok();
        let size = metadata.as_ref().map(std::fs::Metadata::len);
        let changed = metadata.and_then(|metadata| metadata.modified().ok());
        (real, size, changed)
    })
    .await
    .unwrap_or_else(|_| (PathBuf::new(), None, None))
}

/// Runs `spec` with the Codex `agent` until asked to stop or something ends it.
pub(super) async fn run(
    host: &Host,
    fallbacks: &Fallbacks,
    agent: Agent,
    spec: RunSpec,
    mut input: mpsc::Receiver<Input>,
    output: mpsc::Sender<Output>,
) -> End {
    let version = version(&agent.program).await;
    if fallbacks.knows(&version) {
        return program::run(host, agent, spec, input, output).await;
    }
    let mut waiting = VecDeque::new();
    let mut tier = tier_of(&spec);
    let session = match &spec.start {
        Start::Resume { session, .. } => Some(session.as_str()),
        Start::Fresh { .. } => None,
    };
    let mut opening = Opening {
        host,
        agent: &agent,
        spec: &spec,
        session,
        input: &mut input,
        waiting: &mut waiting,
        output: &output,
    };
    let failed = match opening.open(&mut tier).await {
        Ok(opened) => {
            fallbacks.forget(&agent.id);
            let mut run = Run::new(host, &agent, &spec, output, opened, waiting);
            run.ask_tier(tier);
            let end = run.follow(&mut input).await;
            run.finish().await;
            return end;
        }
        Err(failed) => failed,
    };
    // Not its words: they name paths and settings of this computer's.
    let kind = match failed {
        Failed::End(end) => return end,
        Failed::Unsupported(_) => {
            fallbacks.remember(&agent.id, Some(version));
            "unsupported"
        }
        Failed::Refused(_) => "refused",
        Failed::Tier => "tier",
    };
    tracing::info!(
        task = spec.task,
        kind,
        "codex's app server did not get going; codex exec runs the task"
    );
    program::run_with(host, agent, spec, waiting, input, output).await
}
