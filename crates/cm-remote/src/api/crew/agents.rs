//! The agents on the computer that 協作 hands tasks to (`crew.agents`). What runs on the computer
//! (the program, its arguments, Codex's folder) a phone is shown and never changes; it chooses
//! only an agent's model and effort, among those `crew.memberChoices` offers for it.

use serde::{Deserialize, Serialize};

use super::command::CrewCommandText;
use super::words::CrewWorkerKind;
use crate::api::lenient::or_unknown;

/// `crew.agents`: the computer's agents, as a project's settings show them; they are the same in
/// every project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewAgentsQuery {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewAgents {
    /// At most [`MAX_CREW_AGENTS`](crate::api::limits::MAX_CREW_AGENTS).
    #[serde(default)]
    pub agents: Vec<CrewAgent>,
}

/// One agent. It runs as the person, without asking and without a sandbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewAgent {
    /// Short and stable, as a worker names it (`{"agent": "a7k2"}`).
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Never `account`.
    #[serde(default, deserialize_with = "or_unknown")]
    pub kind: CrewWorkerKind,
    /// A `cli` agent: the product's own name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cli: Option<String>,
    /// The program, the home folder written `~`; read-only.
    #[serde(default)]
    pub program: CrewCommandText,
    /// Its fixed arguments, a `custom` agent's only; read-only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<CrewCommandText>,
    /// A Codex agent's own folder, the home folder written `~`; read-only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_home: Option<String>,
    /// `None`: the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Tasks it may run at once.
    #[serde(default)]
    pub concurrency: u32,
    /// What `--version` printed when it was last checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Why it cannot run now, in plain words, without paths or addresses; `None` when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

/// `crew.setAgentChoice`: the agent's model and effort, for every project; absent: its own
/// default. Nothing else of it changes. The answer is the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrewAgentChoice {
    pub project: String,
    /// A [`CrewAgent::id`].
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}
