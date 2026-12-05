//! What a member card may choose (`crew.memberChoices`), as the app's card editor offers it
//! (`features/crew/lineup/model/choices.ts`): an account takes Claude Code's models and efforts,
//! an agent what it said it offers.

use cm_proto::{AgentOptions, ClaudeEngine, ClaudeEngineStanding, HostAgent, HostAgentKind};
use cm_proto::{CrewProblem, InstanceView};
use cm_remote::api::{CrewChoices, CrewEngineChoice, CrewModelChoice, CrewTierChoice};

use super::view::words;

/// Claude Code's efforts, lowest first (`modelCatalog.ts`).
const EFFORTS: &[&str] = &["low", "medium", "high", "xhigh", "max"];
/// The models an account's card may name: the newest of each family by its alias, then some by
/// their full ids (`modelCatalog.ts`).
pub(super) const MODELS: &[(&str, &str)] = &[
    ("opus", "Opus 5.5"),
    ("sonnet", "Sonnet 5.5"),
    ("fable", "Fable 5.2"),
    ("haiku", "Haiku 5.5"),
    ("claude-opus-5", "Opus 5"),
    ("claude-sonnet-5", "Sonnet 5"),
    ("claude-opus-4-8", "Opus 4.8"),
];
/// Models, and efforts or speeds of one, a phone is offered.
const MAX_MODELS: usize = 100;
const MAX_LISTED: usize = 20;
const MAX_LABEL_CHARS: usize = 120;

fn label(text: &str) -> String {
    cm_chat_proto::limits::cut_chars(text, MAX_LABEL_CHARS).to_owned()
}

pub(crate) fn of_account(view: &InstanceView) -> CrewChoices {
    let models = MODELS
        .iter()
        .map(|(id, name)| CrewModelChoice {
            id: (*id).to_owned(),
            label: (*name).to_owned(),
            efforts: EFFORTS.iter().map(|effort| (*effort).to_owned()).collect(),
            tiers: Vec::new(),
        })
        .collect();
    let mut choices = CrewChoices {
        models,
        ..CrewChoices::default()
    };
    let engines = view
        .status
        .engines
        .as_deref()
        .filter(|engines| !engines.is_one_sign_in);
    if let Some(engines) = engines {
        choices.engines = ClaudeEngine::ALL
            .into_iter()
            .map(|engine| {
                let problem = match engines.of(engine).state {
                    ClaudeEngineStanding::Ready => None,
                    ClaudeEngineStanding::NeedsAuthorization => {
                        Some(CrewProblem::NeedsAuthorization)
                    }
                    ClaudeEngineStanding::Ended | ClaudeEngineStanding::SignedOut => {
                        Some(CrewProblem::SignedOut)
                    }
                };
                CrewEngineChoice {
                    engine: words::engine(engine),
                    is_ready: problem.is_none(),
                    problem: problem.map(words::problem),
                }
            })
            .collect();
        choices.engine = Some(words::engine(engines.resolve(None, view.instance.engine)));
    }
    choices
}

/// `options`: what it answered when asked; `None` when it could not be.
pub(crate) fn of_agent(agent: &HostAgent, options: Option<AgentOptions>) -> CrewChoices {
    let unreadable = CrewChoices {
        is_unreadable: true,
        ..CrewChoices::default()
    };
    let Some(options) = options.filter(|options| options.problem.is_none()) else {
        return unreadable;
    };
    let default = agent
        .model
        .clone()
        .filter(|model| options.models.iter().any(|offered| offered.id == *model))
        .or_else(|| {
            options
                .models
                .iter()
                .find(|model| model.is_default)
                .map(|model| model.id.clone())
        });
    CrewChoices {
        models: options
            .models
            .into_iter()
            .take(MAX_MODELS)
            .map(|model| CrewModelChoice {
                label: label(&model.label),
                efforts: model.efforts.into_iter().take(MAX_LISTED).collect(),
                tiers: model
                    .tiers
                    .into_iter()
                    .filter(|_| agent.kind == HostAgentKind::Codex)
                    .take(MAX_LISTED)
                    .map(|tier| CrewTierChoice {
                        label: label(&tier.label),
                        description: tier.description.as_deref().map(label),
                        id: tier.id,
                    })
                    .collect(),
                id: model.id,
            })
            .collect(),
        default_model: default,
        ..CrewChoices::default()
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{AgentModel, AgentTier};
    use pretty_assertions::assert_eq;

    use super::*;

    fn agent(model: Option<&str>) -> HostAgent {
        HostAgent {
            id: "a7k2".into(),
            name: "Codex".into(),
            kind: HostAgentKind::Codex,
            cli: None,
            program: "/opt/homebrew/bin/codex".into(),
            args: vec!["--secret".into()],
            model: model.map(str::to_owned),
            effort: None,
            concurrency: 1,
            version: None,
            problem: None,
            codex_home: None,
        }
    }

    fn model(id: &str, is_default: bool) -> AgentModel {
        AgentModel {
            id: id.into(),
            label: id.to_uppercase(),
            description: None,
            efforts: vec!["low".into()],
            default_effort: None,
            tiers: vec![AgentTier {
                id: "priority".into(),
                label: "Fast".into(),
                description: Some("1.5x usage".into()),
            }],
            is_default,
        }
    }

    #[test]
    fn an_agent_offers_what_it_said_and_one_that_cannot_be_asked_says_so() {
        let options = AgentOptions {
            models: vec![model("a", false), model("b", true)],
            problem: None,
        };
        let offered = of_agent(&agent(None), Some(options.clone()));
        assert_eq!(offered.default_model.as_deref(), Some("b"));
        assert_eq!(offered.models[0].tiers[0].id, "priority");
        assert!(!offered.is_unreadable && offered.engines.is_empty());
        let set = of_agent(&agent(Some("a")), Some(options));
        assert_eq!(set.default_model.as_deref(), Some("a"));
        for unreadable in [
            None,
            Some(AgentOptions {
                models: Vec::new(),
                problem: Some("gone from /opt/x".into()),
            }),
        ] {
            let offered = of_agent(&agent(None), unreadable);
            assert!(offered.is_unreadable && offered.models.is_empty());
            assert!(!serde_json::to_string(&offered).unwrap().contains("/opt"));
        }
    }

    /// The app's editor and a phone's offer the same.
    #[test]
    fn the_accounts_models_and_efforts_are_the_apps_own() {
        const CATALOG: &str =
            include_str!("../../../../../apps/desktop/src/features/claudeChat/modelCatalog.ts");
        let rows: Vec<(String, String)> = CATALOG
            .lines()
            .filter_map(|line| {
                let row = line.trim().strip_prefix("{ value: '")?;
                let (value, rest) = row.split_once("', name: '")?;
                let (name, _) = rest.split_once('\'')?;
                Some((value.to_owned(), name.to_owned()))
            })
            .collect();
        let offered: Vec<(String, String)> = MODELS
            .iter()
            .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
            .collect();
        assert_eq!(rows, offered);
        let efforts = EFFORTS
            .iter()
            .map(|effort| format!("'{effort}'"))
            .collect::<Vec<_>>()
            .join(", ");
        assert!(CATALOG.contains(&format!("EFFORTS = [{efforts}]")));
    }
}
