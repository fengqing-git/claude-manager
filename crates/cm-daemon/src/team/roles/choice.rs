//! The model and reasoning effort a run of a team's task starts on (`docs/role-teams.md`
//! 〈成員的模型與強度〉): what the person set for its member in the role, else what the task
//! itself asked for, else the role's (for members that run Claude Code), else the member's own. Read at the start of
//! every run, so a change applies from the next one and a member taking a task over runs on
//! its own. Also the check of what a person gives an assignment.

use cm_model::InstanceId;
use cm_proto::{
    AgentModel, ApiError, CLAUDE_EFFORTS, CLAUDE_MODELS, HostAgentKind, TeamMemberRef, TeamRole,
    is_claude_effort, is_claude_model,
};

use super::super::Team;
use super::super::agents::{Agent, Problem};
use super::super::models::{self, CLAUDE_DEFAULT};
use super::super::stream;

/// A model and an effort, either left to what comes after it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Choice {
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
}

impl Choice {
    pub(crate) fn of_role(role: &TeamRole) -> Self {
        Self {
            model: role.model.clone(),
            effort: role.effort.clone(),
        }
    }

    /// What `worker`'s assignment in `role` sets; nothing when it is not in the role.
    pub(crate) fn of_member(role: &TeamRole, worker: &TeamMemberRef) -> Self {
        role.members
            .iter()
            .find(|member| &member.worker == worker)
            .map(|member| Self {
                model: member.model.clone(),
                effort: member.effort.clone(),
            })
            .unwrap_or_default()
    }

    fn is_empty(&self) -> bool {
        self.model.is_none() && self.effort.is_none()
    }
}

/// Who runs it, as far as its model goes.
pub(in crate::team) enum Runner {
    /// Claude Code in an account's Linux.
    Account,
    Agent {
        kind: HostAgentKind,
        /// The defaults the person gave the agent.
        own: Choice,
        /// What the task holds from runs of this same agent: a model picked after one was
        /// refused, or the one it ran on.
        carried: Option<Choice>,
    },
}

/// Claude Code's choice, 監工's included: each of model and effort from the first of `layers`
/// that sets it; none leaves Claude Code's own.
pub(crate) fn for_claude(layers: &[&Choice]) -> Choice {
    let first = |pick: fn(&Choice) -> &Option<String>| {
        layers.iter().find_map(|choice| pick(choice).clone())
    };
    Choice {
        model: first(|choice| &choice.model),
        effort: first(|choice| &choice.effort),
    }
}

/// What a run starts on: the member's own in the role first, as the person set it to decide
/// what each account runs on, then what the task asked for, then the role's. An agent's model
/// and effort go together, as its own list pairs them: they come from the first that sets
/// either. A role's default names Claude Code's models, so only a Claude Code agent takes it.
pub(in crate::team) fn resolve(
    asked: &Choice,
    assignment: &Choice,
    role: &Choice,
    runner: Runner,
) -> Choice {
    match runner {
        Runner::Account => for_claude(&[assignment, asked, role]),
        Runner::Agent { kind, own, carried } => {
            let none = Choice::default();
            let role = if kind == HostAgentKind::ClaudeCode {
                role
            } else {
                &none
            };
            [assignment, asked, role]
                .into_iter()
                .find(|choice| !choice.is_empty())
                .cloned()
                .or_else(|| carried.filter(|carried| !carried.is_empty()))
                .unwrap_or(own)
        }
    }
}

fn refused(field: &str, reason: &str, worker: &TeamMemberRef, message: String) -> ApiError {
    ApiError::invalid_request(message)
        .with_param("field", field)
        .with_param("reason", reason)
        .with_param("worker", worker.key())
}

impl Team {
    /// What a run of the task `job` starts on with `doer` doing it, from its role as the team
    /// has it now; `asked` is what the task asked for. `None` for a task of no role, which
    /// keeps what it holds.
    pub(in crate::team) async fn run_choice(
        &self,
        job: &cm_proto::TeamJob,
        doer: &super::super::task::Doer,
        asked: &Choice,
        carried: Option<Choice>,
    ) -> Option<Choice> {
        let (team_id, role_id) = super::place::role_of(job)?;
        let team = self.role_team(team_id).await;
        let role = team
            .as_ref()
            .and_then(|team| team.roles.iter().find(|role| role.id == role_id));
        let (worker, runner) = match doer {
            super::super::task::Doer::Account(account) => {
                (TeamMemberRef::Account(*account), Runner::Account)
            }
            super::super::task::Doer::Agent(agent) => (
                TeamMemberRef::Agent(agent.id.clone()),
                Runner::Agent {
                    kind: agent.kind,
                    own: Choice {
                        model: self.default_model(agent),
                        effort: agent.effort.clone(),
                    },
                    carried,
                },
            ),
        };
        let (assignment, role) = role.map_or_else(Default::default, |role| {
            (Choice::of_member(role, &worker), Choice::of_role(role))
        });
        Some(resolve(asked, &assignment, &role, runner))
    }

    /// Whether `worker` offers `choice`, which a person gives its assignment in a role: an
    /// account one of the app's Claude Code models (or of its own list, as its Claude Code
    /// last gave it) and one of Claude Code's efforts; an agent a model and effort of its own
    /// list (`team.agentOptions`).
    pub(crate) async fn check_member_choice(
        &self,
        worker: &TeamMemberRef,
        choice: &Choice,
    ) -> Result<(), ApiError> {
        if choice.is_empty() {
            return Ok(());
        }
        match worker {
            TeamMemberRef::Account(account) => {
                self.check_account_choice(*account, worker, choice).await
            }
            TeamMemberRef::Agent(id) => self.check_agent_choice(id, worker, choice).await,
        }
    }

    async fn check_account_choice(
        &self,
        account: InstanceId,
        worker: &TeamMemberRef,
        choice: &Choice,
    ) -> Result<(), ApiError> {
        if let Some(model) = choice.model.as_deref()
            && !is_claude_model(model)
        {
            let listed: Vec<String> = self
                .account_models(account)
                .await
                .map(|(models, _)| {
                    models
                        .into_iter()
                        .map(|model| model.id)
                        .filter(|id| id != CLAUDE_DEFAULT && !is_claude_model(id))
                        .collect()
                })
                .unwrap_or_default();
            if !listed.iter().any(|known| known == model) {
                let offered: Vec<&str> = CLAUDE_MODELS
                    .iter()
                    .copied()
                    .chain(listed.iter().map(String::as_str))
                    .collect();
                return Err(refused(
                    "model",
                    "unknown_model",
                    worker,
                    format!(
                        "{} is not a Claude Code model this account offers: {}",
                        stream::clean(model, 60),
                        offered.join(", ")
                    ),
                ));
            }
        }
        if let Some(effort) = choice.effort.as_deref()
            && !is_claude_effort(effort)
        {
            return Err(refused(
                "effort",
                "unknown_effort",
                worker,
                format!(
                    "{} is not a Claude Code effort: {}",
                    stream::clean(effort, 30),
                    CLAUDE_EFFORTS.join(", ")
                ),
            ));
        }
        Ok(())
    }

    async fn check_agent_choice(
        &self,
        id: &str,
        worker: &TeamMemberRef,
        choice: &Choice,
    ) -> Result<(), ApiError> {
        let owned = id.to_owned();
        let agent = self
            .store
            .call(move |store| store.host_agent(&owned))
            .await?
            .and_then(Agent::from_record)
            .ok_or_else(|| ApiError::not_found("agent", stream::clean(id, 40)))?;
        let field = if choice.model.is_some() {
            "model"
        } else {
            "effort"
        };
        let offered = match self.models_of(agent.kind, &agent.program, false).await {
            Ok(offered) => offered,
            Err(Problem::NoModelList) => {
                return Err(refused(
                    field,
                    "no_choices",
                    worker,
                    format!(
                        "{} takes no model or effort Claude Manager can set; leave them out",
                        agent.name
                    ),
                ));
            }
            Err(problem) => {
                return Err(refused(
                    field,
                    "choices_unknown",
                    worker,
                    format!(
                        "Claude Manager could not read the models {} offers ({}); leave the \
                         model and effort out to use its own, or try again",
                        agent.name,
                        super::super::agents::options::english(&problem)
                    ),
                ));
            }
        };
        check_offered(&offered, worker, choice)
    }
}

/// `choice` against an agent's own list: its model must be there, and its effort one that
/// model (or its default one) takes.
fn check_offered(
    offered: &[AgentModel],
    worker: &TeamMemberRef,
    choice: &Choice,
) -> Result<(), ApiError> {
    let model = choice.model.as_deref();
    if let Some(model) = model
        && !offered.iter().any(|known| known.id == model)
    {
        let problem = models::check(offered, Some(model), None)
            .err()
            .unwrap_or_default();
        return Err(refused("model", "unknown_model", worker, problem));
    }
    models::check(offered, model, choice.effort.as_deref())
        .map_err(|problem| refused("effort", "unknown_effort", worker, problem))
}

#[cfg(test)]
#[path = "choice_tests.rs"]
mod tests;
