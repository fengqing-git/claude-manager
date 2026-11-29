//! Agents on this computer (`docs/delegation.md`〈這台電腦上的 agent〉): Codex CLI, Claude
//! Code, Gemini CLI, Antigravity CLI, the agent CLIs in the catalog, or a program the user
//! names, registered by the user and run as the user, without asking and without a sandbox,
//! in a task's worktree. A main account's Linux only ever gives them text.

pub(super) mod antigravity;
pub(super) mod catalog;
mod check;
pub(super) mod codex;
mod command;
mod computer;
pub(super) mod gemini;
mod identity;
pub(super) mod options;
pub(super) mod plain;
mod problem;
mod process;
mod program;
mod registry;
pub(super) mod run;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_catalog;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_quota;
#[cfg(test)]
mod tests_real;
#[cfg(unix)]
mod tree;

use std::path::PathBuf;

use cm_proto::HostAgentKind;
use cm_store::HostAgentRecord;

use self::catalog::Cli;
pub(crate) use self::computer::Computer;
pub(super) use self::problem::Problem;
pub(super) use self::program::problem as program_problem;

/// A registered agent, as tasks use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Agent {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) kind: HostAgentKind,
    /// Which catalog CLI a `cli` agent is; `None` for every other kind.
    pub(super) cli: Option<&'static Cli>,
    pub(super) program: PathBuf,
    pub(super) args: Vec<String>,
    pub(super) model: Option<String>,
    /// Reasoning effort for the agent's own setting; `None` uses its default.
    pub(super) effort: Option<String>,
    pub(super) concurrency: u32,
    pub(super) version: Option<String>,
}

impl Agent {
    /// `None` for a row whose kind or catalog CLI this daemon does not know.
    pub(super) fn from_record(record: HostAgentRecord) -> Option<Self> {
        let kind = kind_from_name(&record.kind)?;
        let cli = match (kind, record.cli.as_deref()) {
            (HostAgentKind::Cli, Some(id)) => Some(catalog::find(id)?),
            (HostAgentKind::Cli, None) | (_, Some(_)) => return None,
            (_, None) => None,
        };
        Some(Self {
            kind,
            cli,
            id: record.id,
            name: record.name,
            program: PathBuf::from(record.program),
            args: record.args,
            model: record.model,
            effort: record.effort,
            concurrency: record.concurrency,
            version: record.version,
        })
    }

    pub(super) fn record(&self, created_at: jiff::Timestamp) -> HostAgentRecord {
        HostAgentRecord {
            id: self.id.clone(),
            name: self.name.clone(),
            kind: kind_name(self.kind).to_owned(),
            cli: self.cli.map(|cli| cli.id.to_owned()),
            program: self.program.display().to_string(),
            args: self.args.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            concurrency: self.concurrency,
            version: self.version.clone(),
            created_at,
        }
    }

    /// Whether a task goes on from where it stopped by running it again: a custom program
    /// and a catalog CLI keep no conversation Claude Manager can continue.
    pub(super) fn is_rerun(&self) -> bool {
        is_rerun(self.kind)
    }

    /// What the agent is, for logs and the main account: its kind, or its catalog CLI.
    pub(super) fn what(&self) -> &'static str {
        self.cli.map_or_else(|| kind_name(self.kind), |cli| cli.id)
    }
}

pub(super) fn is_rerun(kind: HostAgentKind) -> bool {
    matches!(kind, HostAgentKind::Custom | HostAgentKind::Cli)
}

pub(super) fn kind_name(kind: HostAgentKind) -> &'static str {
    match kind {
        HostAgentKind::Codex => "codex",
        HostAgentKind::ClaudeCode => "claude_code",
        HostAgentKind::Gemini => "gemini",
        HostAgentKind::Antigravity => "antigravity",
        HostAgentKind::Custom => "custom",
        HostAgentKind::Cli => "cli",
    }
}

fn kind_from_name(name: &str) -> Option<HostAgentKind> {
    [
        HostAgentKind::Codex,
        HostAgentKind::ClaudeCode,
        HostAgentKind::Gemini,
        HostAgentKind::Antigravity,
        HostAgentKind::Custom,
        HostAgentKind::Cli,
    ]
    .into_iter()
    .find(|kind| kind_name(*kind) == name)
}
