//! The table of what a command's words say members can change, as the desktop's
//! `commandRisk.ts` reads it: a phone given it warns of the same.

use cm_crew_news::COMMAND_RISK_RULES;
use serde_json::Value;

fn words(rules: &Value, name: &str) -> Vec<String> {
    rules[name]
        .as_array()
        .unwrap_or_else(|| panic!("{name} is a list"))
        .iter()
        .map(|word| word.as_str().expect("a word").to_owned())
        .collect()
}

#[test]
fn the_table_names_every_kind_of_word_the_app_reads() {
    let rules: Value = serde_json::from_str(COMMAND_RISK_RULES).expect("JSON");
    assert_eq!(rules["operators"], ";|&()<>");
    for (name, one) in [
        ("scriptExtensions", "sh"),
        ("runners", "make"),
        ("shells", "bash"),
        ("git", "gh"),
        ("interpreters", "python3"),
    ] {
        let listed = words(&rules, name);
        assert!(listed.iter().any(|word| word == one), "{name} has {one}");
        // The app makes patterns of them: a word is letters, digits, `.`, `-` and `_` alone.
        assert!(listed.iter().all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        }));
    }
    assert_eq!(rules["taskCommands"]["bun"], "run");
}
