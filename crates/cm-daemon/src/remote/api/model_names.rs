//! The models a phone is shown: those the account's Claude Code lists now, each with a name a
//! person reads, and the one in use among them. Where the computer has only a model's id (the CLI
//! reports the model a conversation runs on by its full name, `claude-opus-5-6`), the name is made
//! by the rule everything else names it by; an id not built so keeps its own spelling.

use cm_chat_proto::ModelChoice;
use cm_proto::claude_model_name;

const LONG_CONTEXT: &str = "[1m]";

/// What a person calls the model `id`, or `None` for an id that says no name.
pub(crate) fn display_name(id: &str) -> Option<String> {
    let name = claude_model_name(id)?;
    Some(if id.trim().ends_with(LONG_CONTEXT) {
        format!("{name} (1M context)")
    } else {
        name
    })
}

/// `choice` with a name a person reads, when the computer had only its id.
pub(crate) fn named(choice: ModelChoice) -> ModelChoice {
    let is_bare = choice.label.trim().is_empty() || choice.label.trim() == choice.id;
    let label = match display_name(&choice.id) {
        Some(name) if is_bare => name,
        _ if is_bare => choice.id.clone(),
        _ => choice.label.clone(),
    };
    ModelChoice { label, ..choice }
}

/// Every name Claude Code takes `models` by: their ids, and the full names they stand for.
pub(crate) fn taken_by(models: Vec<ModelChoice>) -> Vec<String> {
    models
        .into_iter()
        .flat_map(|choice| std::iter::once(choice.id).chain(choice.model))
        .collect()
}

/// What a phone is shown of `offered`, and `in_use` as one of its ids. Earlier models are left
/// out, which a phone would show among the others, but for one that is in use.
pub(crate) fn shown(
    offered: Vec<ModelChoice>,
    in_use: Option<String>,
) -> (Vec<ModelChoice>, Option<String>) {
    let row = in_use.as_deref().and_then(|in_use| {
        let is_id = |choice: &&ModelChoice| choice.id == in_use;
        let is_named = |choice: &&ModelChoice| choice.model.as_deref() == Some(in_use);
        let found = offered.iter().find(is_id).or(offered.iter().find(is_named));
        found.map(|choice| choice.id.clone())
    });
    let mut models: Vec<ModelChoice> = offered
        .into_iter()
        .filter(|choice| !choice.is_older || row.as_ref() == Some(&choice.id))
        .map(named)
        .collect();
    if row.is_some() {
        return (models, row);
    }
    if let Some(id) = &in_use
        && let Some(label) = display_name(id)
    {
        models.push(ModelChoice {
            id: id.clone(),
            label,
            ..ModelChoice::default()
        });
    }
    (models, in_use)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choice(id: &str, label: &str, model: &str) -> ModelChoice {
        ModelChoice {
            id: id.to_owned(),
            label: label.to_owned(),
            model: Some(model.to_owned()),
            ..ModelChoice::default()
        }
    }

    #[test]
    fn a_model_is_taken_by_its_id_and_by_its_full_name() {
        let listed = vec![
            choice("opus", "Opus 6", "claude-opus-6"),
            ModelChoice {
                id: "mine".to_owned(),
                ..ModelChoice::default()
            },
        ];
        assert_eq!(taken_by(listed), ["opus", "claude-opus-6", "mine"]);
    }

    #[test]
    fn names_the_models_the_cli_reports_by_id() {
        for (id, name) in [
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-sonnet-4-5-20250929", "Sonnet 4.5"),
            ("claude-3-5-sonnet-20241022", "Sonnet 3.5"),
            ("claude-sonata-7", "Sonata 7"),
            ("Sonnet", "Sonnet"),
            ("sonnet[1m]", "Sonnet (1M context)"),
            ("claude-sonnet-4-5[1m]", "Sonnet 4.5 (1M context)"),
        ] {
            assert_eq!(display_name(id).as_deref(), Some(name), "{id}");
        }
        for id in ["default", "gpt-5", "claude-", "", "[1m]"] {
            assert_eq!(display_name(id), None, "{id}");
        }
    }

    #[test]
    fn keeps_the_names_it_has_and_fills_in_a_bare_id() {
        for (id, label, shown) in [
            ("opus", "Opus (recommended)", "Opus (recommended)"),
            ("claude-opus-5-5", "claude-opus-5-5", "Opus 5.5"),
            ("my-gateway-model", "", "my-gateway-model"),
        ] {
            assert_eq!(named(choice(id, label, id)).label, shown);
        }
    }

    #[test]
    fn the_model_in_use_is_shown_once_under_its_rows_id() {
        let offered = || {
            vec![
                choice("opus", "Opus 6", "claude-opus-6"),
                choice("sonnet", "Sonnet 5.6", "claude-sonnet-5-6"),
                ModelChoice {
                    is_older: true,
                    ..choice("claude-opus-5-6", "Opus 5.6", "claude-opus-5-6")
                },
            ]
        };
        for (in_use, labels, id) in [
            (None, &["Opus 6", "Sonnet 5.6"][..], None),
            (
                Some("claude-opus-6"),
                &["Opus 6", "Sonnet 5.6"],
                Some("opus"),
            ),
            (Some("sonnet"), &["Opus 6", "Sonnet 5.6"], Some("sonnet")),
            (
                Some("claude-opus-5-6"),
                &["Opus 6", "Sonnet 5.6", "Opus 5.6"],
                Some("claude-opus-5-6"),
            ),
            (
                Some("claude-opus-6[1m]"),
                &["Opus 6", "Sonnet 5.6", "Opus 6 (1M context)"],
                Some("claude-opus-6[1m]"),
            ),
            (
                Some("gateway-x"),
                &["Opus 6", "Sonnet 5.6"],
                Some("gateway-x"),
            ),
        ] {
            let (models, shown_id) = shown(offered(), in_use.map(str::to_owned));
            let shown: Vec<&str> = models.iter().map(|choice| choice.label.as_str()).collect();
            assert_eq!(shown, labels, "{in_use:?}");
            assert_eq!(shown_id.as_deref(), id, "{in_use:?}");
        }
    }
}
