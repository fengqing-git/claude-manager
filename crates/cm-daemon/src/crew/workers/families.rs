//! The model families of an agent whose families each have their own usage (Antigravity's
//! Gemini and Claude/GPT) at their limit while the agent as a whole works, for its cards.

use std::collections::BTreeMap;

use cm_proto::{CrewFamilyRest, TeamMemberRef, TeamQuotaReading};
use jiff::Timestamp;

use super::SignIn;
use crate::crew::{Crew, State};

impl Crew {
    /// `worker`'s families at their limit, each with the cards whose new tasks run in it and
    /// the families that go on: those of its cards, its tasks and its usage's named windows.
    pub(super) fn family_rests(
        &self,
        state: &State,
        worker: &TeamMemberRef,
        windows: &[TeamQuotaReading],
        now: Timestamp,
    ) -> Vec<CrewFamilyRest> {
        // The family a named window of its usage is of.
        let family_named = |name: &str| match worker {
            TeamMemberRef::Agent(agent) => {
                let kind = state.agents.get(agent)?.kind?;
                crate::team::agent_quota::model_family(kind, name)
            }
            TeamMemberRef::Antigravity(_) => Some(name.to_owned()),
            TeamMemberRef::Account(_) | TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => None,
        };
        let mut cards: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for card in state
            .projects
            .iter()
            .flat_map(|project| &project.view.members)
            .filter(|card| card.worker == *worker)
        {
            if let Some(family) = state.card_sign_in(card).family {
                cards.entry(family).or_default().push(card.id.clone());
            }
        }
        let named = windows.iter().filter_map(|reading| reading.name.as_deref());
        let families = state
            .tasks
            .values()
            .filter(|task| task.worker == *worker)
            .filter_map(|task| state.sign_in(task).family)
            .chain(named.filter_map(family_named));
        for family in families {
            cards.entry(family).or_default();
        }
        let resting: BTreeMap<&String, Option<Timestamp>> = cards
            .keys()
            .filter_map(|family| {
                let sign_in = SignIn {
                    family: Some(family.clone()),
                    ..SignIn::from(worker)
                };
                Some((family, self.rest_of(state, &sign_in, now)?))
            })
            .collect();
        let others: Vec<String> = cards
            .keys()
            .filter(|family| !resting.contains_key(family))
            .cloned()
            .collect();
        resting
            .into_iter()
            .map(|(family, until)| CrewFamilyRest {
                family: family.clone(),
                until,
                cards: cards.get(family).cloned().unwrap_or_default(),
                others: others.clone(),
            })
            .collect()
    }
}
