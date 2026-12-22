//! The model and effort a card and its tasks name, as far as the agent CLI from the catalog that
//! does them takes these (`docs/delegation.md`〈目錄 CLI 的模型與推理強度〉). A run leaves out what
//! its CLI does not take, so that is refused where it is written: a task would name what it does
//! not run with. What another worker takes, it says itself as a run starts.

use cm_proto::{ApiError, CrewMember, TeamMemberRef};

use super::AgentReading;
use crate::crew::State;
use crate::crew::directory::validate::invalid;

/// A model and an effort, none where they are left to who does the work.
type Chosen = (Option<String>, Option<String>);

impl State {
    fn agent_of(&self, worker: &TeamMemberRef) -> Option<&AgentReading> {
        match worker {
            TeamMemberRef::Agent(agent) => self.agents.get(agent),
            TeamMemberRef::Account(_) => None,
        }
    }

    /// What `card` names, without what its CLI does not take: a card from before this was
    /// checked may still name it.
    pub(in crate::crew) fn choice_of(&self, card: &CrewMember) -> Chosen {
        let (model, effort) = (card.model.clone(), card.effort.clone());
        let agent = self.agent_of(&card.worker);
        let Some((agent, cli)) = agent.and_then(|agent| Some((agent, agent.cli?))) else {
            return (model, effort);
        };
        let model = model.filter(|model| cli.checked_model(model).is_ok());
        let has_model = model.is_some() || agent.model.is_some();
        let effort = effort.filter(|effort| cli.checked_effort_with(effort, has_model).is_ok());
        (model, effort)
    }

    /// What a task of `card` runs with: the model and effort written for it, else the card's.
    /// The card's effort was chosen for the model its tasks run with otherwise, and goes to no
    /// other one.
    pub(in crate::crew) fn choice_for(
        &self,
        card: &CrewMember,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<Chosen, ApiError> {
        let (card_model, card_effort) = self.choice_of(card);
        let own = self.agent_of(&card.worker);
        let usual = card_model
            .as_deref()
            .or(own.and_then(|agent| agent.model.as_deref()));
        let is_another = model.is_some() && model.as_deref() != usual;
        let has_model = model.is_some() || usual.is_some();
        self.check_taken(&card.worker, model.as_deref(), effort.as_deref(), has_model)?;
        let effort = effort.or(card_effort.filter(|_| !is_another));
        Ok((model.or(card_model), effort))
    }

    /// A card about to be kept, with what its CLI takes. Refuses anything else that is new on
    /// it; what it named `before` already is left out, so that the rest can still be changed.
    pub(in crate::crew) fn card_as_taken(
        &self,
        mut card: CrewMember,
        before: Option<&CrewMember>,
    ) -> Result<CrewMember, ApiError> {
        let before = before.filter(|before| before.worker == card.worker);
        let is_new_model = before.is_none_or(|before| before.model != card.model);
        let is_new_effort = before.is_none_or(|before| before.effort != card.effort);
        let model = card.model.as_deref().filter(|_| is_new_model);
        let effort = card.effort.as_deref().filter(|_| is_new_effort);
        let own = self.agent_of(&card.worker);
        let has_model = card.model.is_some() || own.is_some_and(|agent| agent.model.is_some());
        self.check_taken(&card.worker, model, effort, has_model)?;
        (card.model, card.effort) = self.choice_of(&card);
        Ok(card)
    }

    /// Refuses a model or an effort that `worker`'s CLI does not take, in words that say what it
    /// does. `has_model`: whether the run has a model, wherever that is named.
    fn check_taken(
        &self,
        worker: &TeamMemberRef,
        model: Option<&str>,
        effort: Option<&str>,
        has_model: bool,
    ) -> Result<(), ApiError> {
        let Some(cli) = self.agent_of(worker).and_then(|agent| agent.cli) else {
            return Ok(());
        };
        if let Some(model) = model {
            cli.checked_model(model)
                .map_err(|why| invalid("model", "not_taken", why))?;
        }
        if let Some(effort) = effort {
            cli.checked_effort_with(effort, has_model)
                .map_err(|why| invalid("effort", "not_taken", why))?;
        }
        Ok(())
    }
}
