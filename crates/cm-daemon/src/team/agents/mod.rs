//! Agents on this computer (`docs/delegation.md`〈這台電腦上的 agent〉): Codex CLI, Claude
//! Code, Gemini CLI, Antigravity CLI, the agent CLIs in the catalog, or a program the user
//! names, registered by the user and run as the user, without asking and without a sandbox,
//! in a task's worktree. An account's Linux only ever gives them text.

pub(crate) mod antigravity;
pub(crate) mod catalog;
pub(crate) mod check;
pub(crate) mod codex;
mod codex_limits;
pub(crate) mod command;
pub(crate) mod computer;
pub(crate) mod gemini;
pub(crate) mod identity;
pub(crate) mod options;
pub(crate) mod plain;
mod problem;
pub(crate) mod process;
pub(crate) mod program;
mod registry;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_catalog;
#[cfg(test)]
mod tests_real;
#[cfg(unix)]
mod tree;

use std::path::PathBuf;

use cm_proto::HostAgentKind;
use cm_store::HostAgentRecord;

use self::catalog::Cli;
use self::command::Choice;
pub(crate) use self::computer::Computer;
pub(super) use self::computer::Run;
pub(crate) use self::problem::Problem;
pub(crate) use self::program::problem as program_problem;

/// A registered agent, as tasks use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Agent {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: HostAgentKind,
    /// Which catalog CLI a `cli` agent is; `None` for every other kind.
    pub(crate) cli: Option<&'static Cli>,
    pub(crate) program: PathBuf,
    pub(crate) args: Vec<String>,
    pub(crate) model: Option<String>,
    /// Reasoning effort for the agent's own setting; `None` uses its default.
    pub(crate) effort: Option<String>,
    pub(crate) concurrency: u32,
    pub(crate) version: Option<String>,
    /// `codex` only: its own `CODEX_HOME`; `None` is Codex's own.
    pub(crate) codex_home: Option<PathBuf>,
}

impl Agent {
    /// `None` for a row whose kind or catalog CLI this daemon does not know.
    pub(crate) fn from_record(record: HostAgentRecord) -> Option<Self> {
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
            codex_home: record.codex_home.map(PathBuf::from),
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
            codex_home: self
                .codex_home
                .as_ref()
                .map(|home| home.display().to_string()),
        }
    }

    /// What one run uses: the task's model and effort, else the agent's own. A catalog CLI's
    /// own effort goes only with its own model: another may not have it. The other agents say
    /// which model they run, and a task that names that name has not chosen another.
    pub(crate) fn choice<'a>(
        &'a self,
        model: Option<&'a str>,
        effort: Option<&'a str>,
    ) -> Choice<'a> {
        let own = self.model.as_deref();
        let is_another = self.cli.is_some() && model.is_some() && model != own;
        let own_effort = self.effort.as_deref().filter(|_| !is_another);
        Choice {
            model: model.or(own),
            effort: effort.or(own_effort),
        }
    }

    /// Whether a task goes on from where it stopped by running it again: a custom program
    /// and a catalog CLI keep no conversation Claude Manager can continue.
    pub(crate) fn is_rerun(&self) -> bool {
        is_rerun(self.kind)
    }

    /// What the agent is, for logs and the lead: its kind, or its catalog CLI.
    pub(crate) fn what(&self) -> &'static str {
        self.cli.map_or_else(|| kind_name(self.kind), |cli| cli.id)
    }
}

pub(crate) fn is_rerun(kind: HostAgentKind) -> bool {
    matches!(kind, HostAgentKind::Custom | HostAgentKind::Cli)
}

pub(crate) fn kind_name(kind: HostAgentKind) -> &'static str {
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
