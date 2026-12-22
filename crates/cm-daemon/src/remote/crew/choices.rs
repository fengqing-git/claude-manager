//! What a member card may choose (`crew.memberChoices`), as the app's card editor offers it
//! (`features/crew/lineup/model/choices.ts`): what an account's Claude Code offers
//! (`crate::claude_models`), and an agent what it said it does.

use cm_proto::chat::ModelChoice;
use cm_proto::{AgentOptions, ClaudeEngine, ClaudeEngineStanding, HostAgent, HostAgentKind};
use cm_proto::{CrewProblem, InstanceView};
use cm_remote::api::{CrewChoices, CrewEngineChoice, CrewModelChoice, CrewTierChoice};

use super::view::words;

/// Claude Code's efforts, lowest first, for a model it says nothing of.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Models, and efforts or speeds of one, a phone is offered.
const MAX_MODELS: usize = 100;
const MAX_LISTED: usize = 20;
const MAX_LABEL_CHARS: usize = 120;

fn label(text: &str) -> String {
    cm_chat_proto::limits::cut_chars(text, MAX_LABEL_CHARS).to_owned()
}

fn models_of(offered: Vec<ModelChoice>) -> Vec<CrewModelChoice> {
    let mut models: Vec<CrewModelChoice> = Vec::new();
    for model in offered {
        if models.len() < MAX_MODELS && !models.iter().any(|known| known.id == model.id) {
            let efforts = model
                .efforts
                .unwrap_or_else(|| EFFORTS.map(str::to_owned).to_vec());
            models.push(CrewModelChoice {
                label: label(&model.label),
                efforts: efforts.into_iter().take(MAX_LISTED).collect(),
                tiers: Vec::new(),
                id: model.id,
            });
        }
    }
    models
}

/// `offered`: what its Claude Code offers for the engine the account takes, then for each.
pub(crate) fn of_account(view: &InstanceView, offered: Vec<ModelChoice>) -> CrewChoices {
    let mut choices = CrewChoices {
        models: models_of(offered),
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
            model: None,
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

    /// Whatever the account's Claude Code names, a model and a level of a later version too.
    #[test]
    fn an_account_offers_what_its_claude_code_does_once() {
        let choice = |id: &str, label: &str, efforts: Option<&[&str]>| ModelChoice {
            id: id.into(),
            label: label.into(),
            efforts: efforts.map(|levels| levels.iter().map(|&level| level.into()).collect()),
            ..ModelChoice::default()
        };
        let offered = models_of(vec![
            choice("opus", "Opus 6", Some(&["low", "max", "ultra"])),
            choice("haiku", "Haiku 6", Some(&[])),
            choice("claude-opus-5-6", "Opus 5.6", None),
            choice("opus", "Opus 5.6", Some(&["low"])),
        ]);
        let shown: Vec<(&str, &str, usize)> = offered
            .iter()
            .map(|model| (model.id.as_str(), model.label.as_str(), model.efforts.len()))
            .collect();
        assert_eq!(
            shown,
            [
                ("opus", "Opus 6", 3),
                ("haiku", "Haiku 6", 0),
                ("claude-opus-5-6", "Opus 5.6", EFFORTS.len()),
            ]
        );
        assert_eq!(offered[0].efforts, ["low", "max", "ultra"]);
    }
}
