//! A conversation's controls as a phone shows them: every model with a name a person reads, the
//! one it runs on among them. The CLI names that one by its full id, which its menu may not list.

use cm_chat_proto::{ChatControls, ModelChoice};

use super::super::model_names::{display_name, named};

pub(crate) fn controls(given: ChatControls) -> ChatControls {
    let ChatControls {
        mode,
        modes,
        model,
        models,
        effort,
        efforts,
        switching,
        picked_model,
        model_options,
    } = given;
    let mut models: Vec<ModelChoice> = models.into_iter().map(named).collect();
    if let Some(current) = &model
        && !models.iter().any(|choice| choice.id == *current)
        && let Some(label) = display_name(current)
    {
        models.push(ModelChoice {
            id: current.clone(),
            label,
            description: None,
        });
    }
    ChatControls {
        mode,
        modes,
        model,
        models,
        effort,
        efforts,
        switching,
        picked_model,
        model_options,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_a_conversation_runs_on_comes_with_its_name() {
        let shown = controls(ChatControls {
            model: Some("claude-opus-5-5".to_owned()),
            models: vec![ModelChoice {
                id: "sonnet".to_owned(),
                label: "sonnet".to_owned(),
                description: None,
            }],
            ..ChatControls::default()
        });
        let named: Vec<(&str, &str)> = shown
            .models
            .iter()
            .map(|choice| (choice.id.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(
            named,
            vec![("sonnet", "Sonnet"), ("claude-opus-5-5", "Opus 5.5")]
        );
        let unknown = controls(ChatControls {
            model: Some("gateway-x".to_owned()),
            ..ChatControls::default()
        });
        assert!(unknown.models.is_empty(), "nothing to name it by");
    }
}
