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
        let TeamMemberRef::Agent(agent) = worker else {
            return Vec::new();
        };
        let Some(kind) = state.agents.get(agent).and_then(|reading| reading.kind) else {
            return Vec::new();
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
            .chain(named.filter_map(|name| crate::team::agent_quota::model_family(kind, name)));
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
