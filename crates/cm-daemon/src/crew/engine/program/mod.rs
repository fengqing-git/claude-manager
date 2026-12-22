//! Workers on this computer run as programs: Claude Code (stream-json, one program for the whole
//! run, which reads messages as it works), and those that end after each turn and are started
//! again for the next (Codex `exec`, Gemini, Antigravity, the catalog's CLIs, custom programs;
//! their messages wait for the turn's end). A run stays open between turns either way.

mod launch;
pub(super) mod process;
mod run;
#[cfg(test)]
#[cfg(unix)]
mod tests;
#[cfg(test)]
#[cfg(unix)]
mod tests_claude;
#[cfg(test)]
#[cfg(unix)]
mod tests_cli;

use std::collections::VecDeque;

use tokio::sync::mpsc;

use self::run::Run;
use super::host::Host;
use super::{End, Input, Message, Output, RunSpec};
use crate::team::agents::Agent;

/// Runs `spec` with `agent`'s program until asked to stop or something ends it.
pub(super) async fn run(
    host: &Host,
    agent: Agent,
    spec: RunSpec,
    input: mpsc::Receiver<Input>,
    output: mpsc::Sender<Output>,
) -> End {
    run_with(host, agent, spec, VecDeque::new(), input, output).await
}

/// [`run`], with messages that came already.
pub(super) async fn run_with(
    host: &Host,
    mut agent: Agent,
    spec: RunSpec,
    waiting: VecDeque<Message>,
    mut input: mpsc::Receiver<Input>,
    output: mpsc::Sender<Output>,
) -> End {
    let choice = agent.choice(spec.model.as_deref(), spec.effort.as_deref());
    let is_chosen = choice.model.is_some() || choice.effort.is_some();
    if let Some(cli) = agent.cli.filter(|_| is_chosen) {
        agent.cli = Some(host.computer.as_installed(cli, &agent.program).await);
    }
    let mut run = Run::new(host, agent, &spec, output);
    run.wait(waiting);
    let end = match run.begin().await {
        Some(end) => end,
        None => run.follow(&mut input).await,
    };
    run.finish().await;
    end
}
