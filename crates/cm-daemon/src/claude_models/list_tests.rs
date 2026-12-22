use serde_json::{Value, json};

use super::*;
use crate::team::models::claude;

const LEVELS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

fn row(value: &str, resolved: &str, name: &str, description: &str) -> Value {
    json!({"value": value, "resolvedModel": resolved, "displayName": name,
           "description": description, "supportsEffort": true, "supportedEffortLevels": LEVELS})
}

/// As 2.1.354 answers, with the versions and prices given.
fn answer(opus: &str, sonnet: &str) -> Vec<Value> {
    let name = |id: &str| claude_model_name(id).unwrap();
    let mut fable = row(
        "fable",
        "claude-fable-5-2",
        "Fable",
        "Fable 5.2 · For your toughest challenges · $8/$40 per Mtok",
    );
    fable["supportsFastMode"] = json!(true);
    vec![
        row(
            "default",
            opus,
            "Default (recommended)",
            &format!(
                "Use the default model (currently {}) · $4/$20 per Mtok",
                name(opus)
            ),
        ),
        row(
            "opus",
            opus,
            "Opus",
            &format!(
                "{} · For complex work and everyday tasks · $4/$20 per Mtok",
                name(opus)
            ),
        ),
        fable,
        row(
            "sonnet",
            sonnet,
            "Sonnet",
            &format!(
                "{} · Most efficient for simpler tasks · $2/$10 per Mtok",
                name(sonnet)
            ),
        ),
    ]
}

fn reading(models: Vec<Value>) -> Reading {
    Reading::of(&claude(&json!({"models": models}))).unwrap()
}

fn after(before: Option<&Kept>, models: Vec<Value>) -> Kept {
    let version = Some("2.1.354".to_owned());
    Kept::after(before, reading(models), version, Timestamp::UNIX_EPOCH)
}

fn labels(offered: &[ModelChoice], is_older: bool) -> Vec<&str> {
    offered
        .iter()
        .filter(|row| row.is_older == is_older)
        .map(|row| row.label.as_str())
        .collect()
}

#[test]
fn models_are_named_by_what_they_stand_for() {
    let kept = after(None, answer("claude-opus-5-6", "claude-sonnet-5-6"));
    assert_eq!(kept.default_model.as_deref(), Some("claude-opus-5-6"));
    let offered = offered(Some(&kept));
    assert_eq!(
        labels(&offered, false),
        ["Opus 5.6", "Fable 5.2", "Sonnet 5.6"]
    );
    assert_eq!(
        labels(&offered, true),
        ["Opus 5.5", "Sonnet 5.5", "Opus 5", "Sonnet 5", "Opus 4.8"]
    );
    let opus = &offered[0];
    assert_eq!(opus.id, "opus");
    assert_eq!(opus.model.as_deref(), Some("claude-opus-5-6"));
    assert_eq!(
        opus.description.as_deref(),
        Some("For complex work and everyday tasks"),
        "without its name and its price"
    );
    assert_eq!(opus.efforts.as_deref().unwrap(), LEVELS);
    assert_eq!(
        (opus.has_fast, offered[1].has_fast),
        (Some(false), Some(true))
    );
    let earlier = offered
        .iter()
        .find(|row| row.id == "claude-opus-5-5")
        .unwrap();
    assert_eq!(earlier.model.as_deref(), Some("claude-opus-5-5"));
    assert_eq!(earlier.has_fast, Some(true));
}

/// The app's code knows no such model and no such effort.
#[test]
fn a_later_model_shows_by_itself_and_the_one_it_replaced_becomes_an_earlier_one() {
    let before = after(None, answer("claude-opus-5-6", "claude-sonnet-5-6"));
    let mut models = answer("claude-opus-6", "claude-sonnet-5-6");
    models[1]["supportedEffortLevels"] = json!(["low", "max", "ultra"]);
    models[1]["supportsFastMode"] = json!(true);
    models.push(row(
        "saga",
        "claude-saga-1",
        "Saga",
        "Saga 1 · For the longest work",
    ));
    let kept = after(Some(&before), models);
    let offered = offered(Some(&kept));
    assert_eq!(
        labels(&offered, false),
        ["Opus 6", "Fable 5.2", "Sonnet 5.6", "Saga 1"]
    );
    assert_eq!(
        offered[0].efforts.as_deref().unwrap(),
        ["low", "max", "ultra"]
    );
    assert_eq!(offered[0].has_fast, Some(true));
    assert_eq!(
        labels(&offered, true),
        [
            "Opus 5.6",
            "Opus 5.5",
            "Sonnet 5.5",
            "Opus 5",
            "Sonnet 5",
            "Opus 4.8"
        ]
    );
    let replaced = offered.iter().find(|row| row.label == "Opus 5.6").unwrap();
    assert_eq!(replaced.id, "claude-opus-5-6");
    assert_eq!(
        replaced.efforts.as_deref().unwrap(),
        LEVELS,
        "its own, not the new one's"
    );
    assert_eq!(replaced.description, None);
    assert_eq!(offered.iter().filter(|row| row.id == "opus").count(), 1);

    // Another later one, and what the store keeps of it.
    let kept = after(Some(&kept), answer("claude-opus-6-1", "claude-sonnet-5-6"));
    let read_back: Kept = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
    assert_eq!(read_back, kept);
    let offered = super::offered(Some(&read_back));
    assert_eq!(
        &labels(&offered, true)[..3],
        ["Opus 6", "Opus 5.6", "Opus 5.5"]
    );

    // An account that goes back to an earlier Claude Code offers it once.
    let back = after(Some(&kept), answer("claude-opus-5-6", "claude-sonnet-5-6"));
    let offered = super::offered(Some(&back));
    assert_eq!(labels(&offered, false)[0], "Opus 5.6");
    assert_eq!(
        &labels(&offered, true)[..3],
        ["Opus 6.1", "Opus 6", "Opus 5.5"]
    );
}

#[test]
fn before_the_first_reading_no_version_is_claimed() {
    let offered = offered(None);
    assert_eq!(
        labels(&offered, false),
        ["Opus", "Sonnet", "Fable", "Haiku"]
    );
    assert!(
        offered
            .iter()
            .take(4)
            .all(|row| row.efforts.is_none() && row.model.is_none())
    );
    assert_eq!(labels(&offered, true).len(), EARLIER.len());
}

/// `availableModels` of an organization's managed settings, as 2.1.354 answers under it.
#[test]
fn a_family_an_organization_leaves_out_has_no_earlier_models() {
    let allowed = |models: Vec<Value>| {
        let [default, opus, _, sonnet] = answer("claude-opus-5-6", "claude-sonnet-5-6")
            .try_into()
            .unwrap();
        drop(opus);
        let kept = after(None, [vec![default, sonnet], models].concat());
        offered(Some(&kept))
    };
    let newer = "Newer version available · select Opus for Opus 5.6";
    let offered = allowed(vec![row(
        "claude-opus-5-5",
        "claude-opus-5-5",
        "Opus 5.5",
        newer,
    )]);
    assert_eq!(
        labels(&offered, false),
        ["Sonnet 5.6", "Opus 5.5"],
        "the one Opus it allows is no earlier one of anything"
    );
    assert_eq!(labels(&offered, true), ["Sonnet 5.5", "Sonnet 5"]);

    let offered = allowed(vec![row(
        "claude-sonnet-5",
        "claude-sonnet-5",
        "Sonnet 5",
        newer,
    )]);
    assert_eq!(labels(&offered, false), ["Sonnet 5.6"]);
    assert_eq!(
        labels(&offered, true),
        ["Sonnet 5.5", "Sonnet 5"],
        "each once"
    );
}

/// 2.1.323 says `resolvedModel` of its default alone and names the versions in its words.
#[test]
fn an_earlier_claude_code_is_named_by_its_own_words() {
    let models = vec![
        json!({"value": "default", "displayName": "Default (recommended)"}),
        json!({"value": "sonnet", "displayName": "Sonnet 5.5", "description": "Efficient"}),
        json!({"value": "opus", "displayName": "Opus", "description": "Opus 5.5 · Best"}),
        json!({"value": "opus[1m]", "displayName": "Opus (1M context)"}),
        json!({"value": "claude-haiku-4-5-20251001", "displayName": "Haiku",
               "description": "Fastest (claude-haiku-4-5-20251001)"}),
        json!({"value": "gateway-x", "displayName": "My gateway"}),
    ];
    let offered = offered(Some(&after(None, models)));
    assert_eq!(
        labels(&offered, false),
        ["Sonnet 5.5", "Opus 5.5", "Haiku 4.5", "My gateway"]
    );
    assert_eq!(offered[2].description.as_deref(), Some("Fastest"));
    assert!(
        offered[..4]
            .iter()
            .all(|row| row.efforts.is_none() && row.has_fast.is_none())
    );
    assert_eq!(
        labels(&offered, true),
        ["Opus 5", "Sonnet 5", "Opus 4.8"],
        "what it lists is no earlier one"
    );
    assert_eq!(Reading::of(&claude(&json!({"commands": []}))), None);
}
