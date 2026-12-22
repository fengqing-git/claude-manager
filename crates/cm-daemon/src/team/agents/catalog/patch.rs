//! DeepSeek Harness chooses a model only in its settings. A patch file, named for one run after
//! `--patch`, replaces the row that holds the choice, and with it all the row says: the
//! provider, the model and the effort.

use serde_json::json;

/// The settings row of what a new run uses.
const ROW: &str = "agent-default-model";

/// Whose model one named without a provider is.
const PROVIDER: &str = "deepseek-official";

/// The patch that chooses `model`, written `provider/model` unless it is DeepSeek's own. The
/// settings are YAML, which takes JSON as it is.
pub(super) fn text(model: &str, effort: Option<&str>) -> String {
    let (provider, model) = model.split_once('/').unwrap_or((PROVIDER, model));
    let mut config = json!({"provider": provider, "model": model});
    if let Some(effort) = effort {
        config["reasoningEffort"] = effort.into();
    }
    json!([{"id": ROW, "config": config}]).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_names_the_whole_choice() {
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text("deepseek-v4-pro", Some("max")))
                .unwrap(),
            json!([{
                "id": "agent-default-model",
                "config": {
                    "provider": "deepseek-official",
                    "model": "deepseek-v4-pro",
                    "reasoningEffort": "max",
                },
            }])
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&text("openrouter/z-ai/glm-5", None))
                .unwrap(),
            json!([{
                "id": "agent-default-model",
                "config": {"provider": "openrouter", "model": "z-ai/glm-5"},
            }])
        );
    }
}
