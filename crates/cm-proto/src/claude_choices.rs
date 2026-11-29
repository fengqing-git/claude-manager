//! The Claude Code models and reasoning efforts the app offers wherever a person picks them
//! for an account: a role's default (`ROLE_MODELS` of `roleLine.ts`, from `modelCatalog.ts`)
//! and an account's own in one role. `tests/fixtures/claude_choices.json` holds this list
//! and the app's to the same values.

/// `/model`'s aliases before an account's own list is read, then the full ids of the earlier
/// models it no longer lists.
pub const CLAUDE_MODELS: [&str; 7] = [
    "opus",
    "sonnet",
    "fable",
    "haiku",
    "claude-opus-5",
    "claude-sonnet-5",
    "claude-opus-4-8",
];

/// Claude Code's reasoning efforts (`--effort`), lowest first.
pub const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

pub fn is_claude_model(model: &str) -> bool {
    CLAUDE_MODELS.contains(&model)
}

pub fn is_claude_effort(effort: &str) -> bool {
    CLAUDE_EFFORTS.contains(&effort)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_are_the_apps() {
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../tests/fixtures/claude_choices.json")).unwrap();
        let listed =
            |key: &str| -> Vec<String> { serde_json::from_value(fixture[key].clone()).unwrap() };
        assert_eq!(listed("models"), CLAUDE_MODELS);
        assert_eq!(listed("efforts"), CLAUDE_EFFORTS);
        assert!(is_claude_model("claude-opus-4-8") && !is_claude_model("gpt-5"));
        assert!(is_claude_effort("xhigh") && !is_claude_effort("turbo"));
    }
}
