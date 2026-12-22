use serde_json::json;

use super::*;

/// The shape codex-cli 0.163's app-server answered `model/list` with on 2026-11-13, cut down.
fn codex_result() -> Value {
    let efforts = |levels: &[&str]| {
        levels
            .iter()
            .map(|level| json!({"reasoningEffort": level, "description": "…"}))
            .collect::<Vec<_>>()
    };
    json!({"data": [
        {"id": "gpt-6.1-sol", "model": "gpt-6.1-sol", "displayName": "GPT-6.1-Sol",
         "description": "Latest workhorse model for coding and everyday work.", "hidden": false,
         "supportedReasoningEfforts": efforts(&["low", "medium", "high", "xhigh", "max", "ultra"]),
         "defaultReasoningEffort": "low", "isDefault": true, "serviceTiers": [], "upgrade": null},
        {"id": "gpt-6-luna", "displayName": "GPT-6-Luna", "description": "Fast and affordable model for easier tasks.",
         "hidden": false, "supportedReasoningEfforts": efforts(&["low", "medium", "high", "xhigh", "max"]),
         "defaultReasoningEffort": "medium", "isDefault": false},
        {"id": "internal-preview", "displayName": "Hidden", "hidden": true,
         "supportedReasoningEfforts": efforts(&["low"]), "isDefault": false},
        {"id": "--yolo", "displayName": "Bad", "hidden": false, "isDefault": false},
        {"id": "gpt-odd", "hidden": false, "supportedReasoningEfforts": [{"reasoningEffort": "-x"}, {"reasoningEffort": "low"}],
         "defaultReasoningEffort": "max"}
    ], "nextCursor": null})
}

/// The shape Claude Code 2.1.323 answered `initialize` with, without anything but `models`
/// (the real answer also has the account, which is never read).
fn claude_said() -> Value {
    json!({
        "account": {"email": "never-read@example.com"},
        "commands": [],
        "models": [
            {"value": "default", "displayName": "Default (recommended)", "description": "Fable 5.2",
             "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"],
             "resolvedModel": "claude-fable-5-2"},
            {"value": "sonnet", "displayName": "Sonnet 5.5", "description": "Efficient for routine tasks",
             "supportsEffort": true, "supportedEffortLevels": ["low", "medium", "high", "xhigh", "max"]},
            {"value": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5",
             "description": "Fastest for quick answers", "supportsEffort": null, "supportedEffortLevels": null},
            {"value": "claude-sonnet-4-6", "displayName": "Sonnet 4.6", "supportsEffort": true,
             "supportedEffortLevels": ["low", "medium", "high", "max"]}
        ]
    })
}

#[test]
fn reads_the_speeds_codex_lists_for_a_model() {
    let found = codex(&json!({"data": [
        {"id": "gpt-6-astra", "displayName": "GPT-6-Astra", "serviceTiers": [
            {"id": "priority", "name": "Fast", "description": "Faster answers."},
            {"id": "ultrafast", "name": "Ultrafast",
             "description": "The fastest available responses for latency-sensitive work."},
            {"id": "--yolo", "name": "Bad"}, {"name": "No id"}, {"id": "flex", "name": ""}
        ]},
        {"id": "gpt-6-luna", "displayName": "GPT-6-Luna", "serviceTiers": []}
    ]}));
    let listed: Vec<(&str, &str)> = found[0]
        .tiers
        .iter()
        .map(|tier| (tier.id.as_str(), tier.label.as_str()))
        .collect();
    assert_eq!(
        listed,
        [
            ("priority", "Fast"),
            ("ultrafast", "Ultrafast"),
            ("flex", "flex")
        ]
    );
    assert!(found[1].tiers.is_empty());
}

#[test]
fn reads_codexs_model_list() {
    let models = codex(&codex_result());
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(
        ids,
        ["gpt-6.1-sol", "gpt-6-luna", "gpt-odd"],
        "hidden and bad ids are left out"
    );
    assert_eq!(models[0].label, "GPT-6.1-Sol");
    assert_eq!(
        models[0].efforts,
        ["low", "medium", "high", "xhigh", "max", "ultra"]
    );
    assert_eq!(models[0].default_effort.as_deref(), Some("low"));
    assert!(models[0].is_default && !models[1].is_default);
    assert_eq!(models[2].label, "gpt-odd");
    assert_eq!(models[2].efforts, ["low"], "efforts are plain words");
    assert_eq!(models[2].default_effort, None, "a default it does not take");
    assert!(codex(&json!({"data": "nope"})).is_empty());
}

#[test]
fn reads_claude_codes_models_and_nothing_else() {
    let found = claude(&claude_said());
    let models: Vec<&AgentModel> = found.iter().map(|found| &found.model).collect();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "default",
            "sonnet",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-4-6"
        ]
    );
    assert!(models[0].is_default);
    assert_eq!(
        models[1].description.as_deref(),
        Some("Efficient for routine tasks")
    );
    assert!(models[2].efforts.is_empty(), "no effort for that one");
    assert_eq!(models[3].efforts, ["low", "medium", "high", "max"]);
    let shown = serde_json::to_string(&models).unwrap();
    assert!(!shown.contains("never-read"), "{shown}");
    assert_eq!(found[0].model.model.as_deref(), Some("claude-fable-5-2"));
    assert_eq!(models[1].model, None, "2.1.323 said it of its default only");
    assert!(claude(&json!({"account": {}})).is_empty(), "an older one");
}

/// Cut down from 2.1.354's answer, with an effort and a flag of a later version.
#[test]
fn reads_what_a_later_claude_code_adds() {
    let found = claude(&json!({"models": [
        {"value": "opus", "resolvedModel": "claude-opus-6", "displayName": "Opus",
         "supportsEffort": true, "supportedEffortLevels": ["low", "max", "ultra", "--yolo"],
         "supportsFastMode": true, "supportsTeleport": true},
        {"value": "saga", "resolvedModel": "bad id", "displayName": "Saga"}
    ]}));
    assert_eq!(found[0].model.model.as_deref(), Some("claude-opus-6"));
    assert_eq!(found[0].model.efforts, ["low", "max", "ultra"]);
    assert!(found[0].has_fast && !found[1].has_fast);
    assert_eq!(found[1].model.model, None);
}

#[test]
fn claude_codes_answer_is_told_by_its_request() {
    let answer = |id: &str, subtype: &str| {
        json!({"type": "control_response", "response": {"request_id": id, "subtype": subtype,
               "response": {"models": []}, "error": "no"}})
    };
    assert_eq!(claude_request()["request"]["subtype"], "initialize");
    assert_eq!(claude_answer(&json!({"type": "system"})), None);
    assert_eq!(claude_answer(&answer("other", "success")), None);
    assert_eq!(
        claude_answer(&answer(CLAUDE_REQUEST, "success")),
        Some(Ok(&json!({"models": []})))
    );
    assert_eq!(
        claude_answer(&answer(CLAUDE_REQUEST, "error")),
        Some(Err(&json!("no")))
    );
}

#[test]
fn a_model_is_chosen_by_its_alias_or_its_full_name() {
    let models: Vec<AgentModel> = claude(&json!({"models": [
        {"value": "default", "resolvedModel": "claude-opus-6", "displayName": "Default",
         "supportsEffort": true, "supportedEffortLevels": ["low"]},
        {"value": "opus", "resolvedModel": "claude-opus-6", "displayName": "Opus",
         "supportsEffort": true, "supportedEffortLevels": ["low", "ultra"]},
        {"value": "haiku", "resolvedModel": "claude-haiku-6", "displayName": "Haiku"}
    ]}))
    .into_iter()
    .map(|found| found.model)
    .collect();
    for opus in ["opus", "claude-opus-6"] {
        assert_eq!(check(&models, Some(opus), Some("ultra")), Ok(()), "{opus}");
        assert!(check(&models, Some(opus), Some("max")).is_err(), "{opus}");
    }
    assert_eq!(check(&models, Some("claude-haiku-6"), None), Ok(()));
    assert!(check(&models, Some("claude-haiku-6"), Some("low")).is_err());
    assert!(check(&models, Some("claude-opus-5-6"), None).is_err());
}

#[test]
fn choices_must_be_on_the_list() {
    let models = codex(&codex_result());
    assert!(check(&models, None, None).is_ok());
    assert!(check(&models, Some("gpt-6-luna"), Some("max")).is_ok());
    assert!(
        check(&models, Some("gpt-6-luna"), Some("ultra"))
            .unwrap_err()
            .contains("not an effort gpt-6-luna takes: low, medium, high, xhigh, max")
    );
    assert!(
        check(&models, None, Some("ultra")).is_ok(),
        "the default model takes it"
    );
    assert!(
        check(&models, Some("gpt-7"), None)
            .unwrap_err()
            .contains("not one of its models: gpt-6.1-sol, gpt-6-luna, gpt-odd")
    );
    let claude: Vec<AgentModel> = claude(&claude_said())
        .into_iter()
        .map(|found| found.model)
        .collect();
    assert!(
        check(&claude, Some("claude-haiku-4-5-20251001"), Some("low"))
            .unwrap_err()
            .contains("takes no reasoning effort")
    );
    assert!(check(&claude, Some("default"), Some("xhigh")).is_ok());
    assert!(
        check(&[], None, Some("low")).is_err(),
        "an empty list takes nothing"
    );
}

/// As Antigravity CLI 1.5.8 printed them.
#[test]
fn antigravitys_list_and_help_give_models_and_efforts() {
    let listed = "Fetching available models...\n\
                  gemini-3.8-flash-high\tGemini 3.8 Flash (High)\n\
                  claude-opus-4-6-thinking\tClaude Opus 4.6 (Thinking)\n\
                  bad id;rm\tNope\n\
                  not a model line\n";
    let help = "Usage of agy:\n  --dangerously-skip-permissions  Auto-approve all\n  \
                --effort                        Reasoning effort for the current CLI session \
                (low|medium|high|xhigh|max)\n  --model  Model\n";
    let models = antigravity(listed, help);
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["gemini-3.8-flash-high", "claude-opus-4-6-thinking"]);
    assert_eq!(models[1].label, "Claude Opus 4.6 (Thinking)");
    assert_eq!(models[0].efforts, ["low", "medium", "high", "xhigh", "max"]);
    assert!(models.iter().all(|model| !model.is_default));
    assert!(
        antigravity(listed, "--effort  Reasoning effort")[0]
            .efforts
            .is_empty(),
        "no levels listed, none offered"
    );
}
