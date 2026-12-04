//! What a task works with, as the app's lists name it
//! (`features/crew/model/runsWith.ts`): the model and effort its program said, else those chosen
//! for it; an agent's own settings or its model list fill in what neither says. What only the
//! worker itself knows is left out.

use cm_proto::{AgentModel, CrewTask, STANDARD_TIER, TeamMemberRef};
use cm_remote::api as phone;
use cm_remote::api::limits::CREW_RUNS_BYTES;

use super::View;
use super::text::Places;
use crate::crew::AgentReading;
use crate::remote::crew::choices::MODELS;

/// Words that leave the choice to the program rather than name a model or an effort.
const UNNAMED: [&str; 2] = ["default", "auto"];
/// Codex's own names for the speeds it lists.
const TIERS: [(&str, &str); 2] = [("priority", "Fast"), ("ultrafast", "Ultrafast")];
const FAMILIES: [(&str, &str); 4] = [
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
    ("fable", "Fable"),
];
/// More digits are no version: a date.
const MAX_VERSION_DIGITS: usize = 2;

impl View {
    pub(super) fn runs_with(&self, task: &CrewTask, places: &Places) -> phone::CrewRunsWith {
        let agent = match &task.worker {
            TeamMemberRef::Account(_) => None,
            TeamMemberRef::Agent(id) => Some(self.crew.agent_reading(id).unwrap_or_default()),
        };
        let runs = runs_with(task, agent.as_ref());
        let clean = |text: Option<String>| {
            let text = text?;
            let line = text.lines().next().unwrap_or_default();
            let line: String = line.chars().filter(|each| !each.is_control()).collect();
            Some(places.plain(line.trim(), CREW_RUNS_BYTES)).filter(|line| !line.is_empty())
        };
        phone::CrewRunsWith {
            model: clean(runs.model),
            model_name: clean(runs.model_name),
            effort: clean(runs.effort),
            takes_effort: runs.takes_effort,
            tier: clean(runs.tier),
            tier_name: clean(runs.tier_name),
        }
    }
}

fn named(value: Option<&str>) -> Option<&str> {
    let value = value?.trim();
    (!value.is_empty() && !UNNAMED.contains(&value)).then_some(value)
}

/// `agent`: what is known of it when an agent does the task, an account's otherwise.
fn runs_with(task: &CrewTask, agent: Option<&AgentReading>) -> phone::CrewRunsWith {
    let listed: &[AgentModel] = agent
        .map(|agent| agent.models.as_slice())
        .unwrap_or_default();
    let own = |value: fn(&AgentReading) -> Option<&String>| {
        named(agent.and_then(value).map(String::as_str))
    };
    let chosen = named(task.model.as_deref()).or_else(|| own(|agent| agent.model.as_ref()));
    let row = listed.iter().find(|model| match chosen {
        Some(id) => model.id == id,
        None => model.is_default,
    });
    let model = chosen.or_else(|| named(row.map(|row| row.id.as_str())));
    let effort = named(task.effort.as_deref())
        .or_else(|| own(|agent| agent.effort.as_ref()))
        .or_else(|| named(row.and_then(|row| row.default_effort.as_deref())));
    let tier = named_tier(task.tier.as_deref()).filter(|_| agent.is_some());
    phone::CrewRunsWith {
        model: model.map(str::to_owned),
        model_name: model.map(|model| model_name(model, listed)),
        effort: effort.map(str::to_owned),
        takes_effort: effort.is_some() || row.is_none_or(|row| !row.efforts.is_empty()),
        tier: tier.map(str::to_owned),
        tier_name: tier.map(|tier| tier_name(tier, listed)),
    }
}

/// A speed above the standard one.
fn named_tier(tier: Option<&str>) -> Option<&str> {
    tier.filter(|tier| !tier.is_empty() && *tier != STANDARD_TIER)
}

fn tier_name(tier: &str, listed: &[AgentModel]) -> String {
    let labelled = listed
        .iter()
        .flat_map(|model| &model.tiers)
        .find(|found| found.id == tier);
    if let Some(labelled) = labelled {
        return labelled.label.clone();
    }
    match TIERS.iter().find(|(id, _)| *id == tier) {
        Some((_, name)) => (*name).to_owned(),
        None => {
            let mut letters = tier.chars();
            let first = letters.next().map(|first| first.to_ascii_uppercase());
            first.into_iter().chain(letters).collect()
        }
    }
}

fn model_name(id: &str, listed: &[AgentModel]) -> String {
    match listed.iter().find(|model| model.id == id) {
        Some(model) => model.label.clone(),
        None => claude_name(id),
    }
}

/// A Claude model's name, however its id is spelled (`sonnet`, `claude-sonnet-5-5[1m]`); any
/// other id as it is.
fn claude_name(id: &str) -> String {
    let plain = id.split('[').next().unwrap_or(id);
    let pretty = pretty_name(plain);
    let row = MODELS
        .iter()
        .find(|(value, name)| *value == plain || *name == pretty);
    row.map_or(pretty, |(_, name)| (*name).to_owned())
}

/// `claude-opus-5-5` reads as `Opus 5.5`, and the alias `haiku` as `Haiku`.
fn pretty_name(id: &str) -> String {
    let family = FAMILIES
        .iter()
        .filter_map(|(family, name)| Some((id.find(family)?, family.len(), *name)))
        .min_by_key(|(at, ..)| *at);
    let Some((at, length, name)) = family else {
        return id.to_owned();
    };
    let mut rest = &id[at + length..];
    let mut version = Vec::new();
    while version.len() < 2
        && let Some(part) = rest.strip_prefix('-')
    {
        let digits = part.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=MAX_VERSION_DIGITS).contains(&digits) {
            break;
        }
        version.push(&part[..digits]);
        rest = &part[digits..];
    }
    if version.is_empty() {
        name.to_owned()
    } else {
        format!("{name} {}", version.join("."))
    }
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
