//! A conversation's controls as a phone shows them: every model with a name a person reads, the
//! one it runs on among them. The CLI names that one by its full name, which its list may not.

use cm_chat_proto::ChatControls;

use super::super::model_names::shown;

pub(crate) fn controls(given: ChatControls) -> ChatControls {
    let (models, model) = shown(given.models, given.model);
    ChatControls {
        models,
        model,
        ..given
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::ModelChoice;

    use super::*;

    #[test]
    fn the_model_a_conversation_runs_on_comes_with_its_name() {
        let given = |model: &str| ChatControls {
            model: Some(model.to_owned()),
            models: vec![ModelChoice {
                id: "sonnet".to_owned(),
                label: "sonnet".to_owned(),
                ..ModelChoice::default()
            }],
            efforts: vec!["low".to_owned()],
            ..ChatControls::default()
        };
        let shown = controls(given("claude-opus-5-5"));
        let named: Vec<(&str, &str)> = shown
            .models
            .iter()
            .map(|choice| (choice.id.as_str(), choice.label.as_str()))
            .collect();
        assert_eq!(
            named,
            vec![("sonnet", "Sonnet"), ("claude-opus-5-5", "Opus 5.5")]
        );
        assert_eq!(shown.efforts, ["low"], "the rest is as it was");
        let unknown = controls(given("gateway-x"));
        assert_eq!(unknown.models.len(), 1, "nothing to name it by");
        assert_eq!(unknown.model.as_deref(), Some("gateway-x"));
    }
}
