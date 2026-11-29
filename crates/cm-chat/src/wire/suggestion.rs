//! The "always allow" options the CLI suggests with a permission request
//! (`permission_suggestions`, `permission/suggestions.ts`). One that fails its check becomes
//! `None` where it stood, so the index an answer names always points at the CLI's own entry.

use serde::Serialize;
use serde_json::Value;

use super::values::{Object, one_of, sized, utf16_len};

const MAX_SUGGESTIONS: usize = 8;
const MAX_SUGGESTIONS_UNITS: usize = 16 * 1024;
const MAX_RULES: usize = 20;
const MAX_TOOL_UNITS: usize = 256;
const MAX_RULE_UNITS: usize = 2000;
const MAX_MODE_UNITS: usize = 32;
const MAX_DIRECTORIES: usize = 20;
const MAX_DIRECTORY_UNITS: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PermissionSuggestion {
    AddRules {
        rules: Vec<PermissionRule>,
        behavior: RuleBehavior,
        destination: Destination,
    },
    ReplaceRules {
        rules: Vec<PermissionRule>,
        behavior: RuleBehavior,
        destination: Destination,
    },
    RemoveRules {
        rules: Vec<PermissionRule>,
        behavior: RuleBehavior,
        destination: Destination,
    },
    SetMode {
        mode: String,
        destination: Destination,
    },
    AddDirectories {
        directories: Vec<String>,
        destination: Destination,
    },
    RemoveDirectories {
        directories: Vec<String>,
        destination: Destination,
    },
}

impl PermissionSuggestion {
    pub fn destination(&self) -> Destination {
        match self {
            PermissionSuggestion::AddRules { destination, .. }
            | PermissionSuggestion::ReplaceRules { destination, .. }
            | PermissionSuggestion::RemoveRules { destination, .. }
            | PermissionSuggestion::SetMode { destination, .. }
            | PermissionSuggestion::AddDirectories { destination, .. }
            | PermissionSuggestion::RemoveDirectories { destination, .. } => *destination,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRule {
    pub tool_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule_content: Option<String>,
}

impl PermissionRule {
    /// The rule as the CLI writes it: `Tool(content)`, or the bare tool for every use of it.
    pub fn text(&self) -> String {
        match self.rule_content.as_deref() {
            Some(content) if !content.is_empty() => format!("{}({content})", self.tool_name),
            _ => self.tool_name.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleBehavior {
    Allow,
    Deny,
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Destination {
    Session,
    LocalSettings,
    ProjectSettings,
    UserSettings,
    CliArg,
}

const DESTINATIONS: &[(&str, Destination)] = &[
    ("session", Destination::Session),
    ("localSettings", Destination::LocalSettings),
    ("projectSettings", Destination::ProjectSettings),
    ("userSettings", Destination::UserSettings),
    ("cliArg", Destination::CliArg),
];

const BEHAVIORS: &[(&str, RuleBehavior)] = &[
    ("allow", RuleBehavior::Allow),
    ("deny", RuleBehavior::Deny),
    ("ask", RuleBehavior::Ask),
];

fn parse_rule(raw: &Value) -> Option<PermissionRule> {
    let raw = raw.as_object()?;
    let tool_name = sized(raw.get("toolName"), MAX_TOOL_UNITS)?;
    let rule_content = match raw.get("ruleContent") {
        None => None,
        Some(content) => {
            let content = content
                .as_str()
                .filter(|text| utf16_len(text) <= MAX_RULE_UNITS)?;
            Some(content.to_owned())
        }
    };
    Some(PermissionRule {
        tool_name,
        rule_content,
    })
}

/// Every item checked, or `None` when one fails or the count is off.
fn all<T>(
    raw: Option<&Value>,
    limit: usize,
    parse: impl Fn(&Value) -> Option<T>,
) -> Option<Vec<T>> {
    let items = raw?.as_array()?;
    if items.is_empty() || items.len() > limit {
        return None;
    }
    items.iter().map(parse).collect()
}

fn parse_suggestion(raw: &Value) -> Option<PermissionSuggestion> {
    let raw: &Object = raw.as_object()?;
    let destination = one_of(raw.get("destination"), DESTINATIONS)?;
    let rules = || {
        let behavior = one_of(raw.get("behavior"), BEHAVIORS)?;
        Some((all(raw.get("rules"), MAX_RULES, parse_rule)?, behavior))
    };
    let directories = || {
        all(raw.get("directories"), MAX_DIRECTORIES, |item| {
            sized(Some(item), MAX_DIRECTORY_UNITS)
        })
    };
    Some(match raw.get("type")?.as_str()? {
        "addRules" => {
            let (rules, behavior) = rules()?;
            PermissionSuggestion::AddRules {
                rules,
                behavior,
                destination,
            }
        }
        "replaceRules" => {
            let (rules, behavior) = rules()?;
            PermissionSuggestion::ReplaceRules {
                rules,
                behavior,
                destination,
            }
        }
        "removeRules" => {
            let (rules, behavior) = rules()?;
            PermissionSuggestion::RemoveRules {
                rules,
                behavior,
                destination,
            }
        }
        "setMode" => PermissionSuggestion::SetMode {
            mode: sized(raw.get("mode"), MAX_MODE_UNITS)?,
            destination,
        },
        "addDirectories" => PermissionSuggestion::AddDirectories {
            directories: directories()?,
            destination,
        },
        "removeDirectories" => PermissionSuggestion::RemoveDirectories {
            directories: directories()?,
            destination,
        },
        _ => return None,
    })
}

/// `permission.suggestions`: at most eight, a bad one `None` in its place; none at all when the
/// list is not one or is too large.
pub(crate) fn parse_suggestions(raw: Option<&Value>) -> Vec<Option<PermissionSuggestion>> {
    let Some(items) = raw.and_then(Value::as_array) else {
        return Vec::new();
    };
    let size = raw
        .map(|list| utf16_len(&list.to_string()))
        .unwrap_or_default();
    if size > MAX_SUGGESTIONS_UNITS {
        return Vec::new();
    }
    items
        .iter()
        .take(MAX_SUGGESTIONS)
        .map(parse_suggestion)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keeps_a_bad_suggestion_in_its_place() {
        let raw = json!([
            { "type": "addRules", "rules": [{ "toolName": "Bash", "ruleContent": "npm test" }], "behavior": "allow", "destination": "projectSettings" },
            { "type": "addRules", "rules": [], "behavior": "allow", "destination": "session" },
            { "type": "setMode", "mode": "acceptEdits", "destination": "nowhere" },
            { "type": "addDirectories", "directories": ["/w"], "destination": "session" },
        ]);
        let parsed = parse_suggestions(Some(&raw));
        assert_eq!(parsed.len(), 4);
        assert!(
            parsed[0].is_some()
                && parsed[1].is_none()
                && parsed[2].is_none()
                && parsed[3].is_some()
        );
        let Some(PermissionSuggestion::AddRules { rules, .. }) = &parsed[0] else {
            panic!("a rule")
        };
        assert_eq!(rules[0].text(), "Bash(npm test)");
    }

    #[test]
    fn takes_none_from_a_list_too_large() {
        let big =
            json!([{ "type": "setMode", "mode": "x".repeat(17_000), "destination": "session" }]);
        assert!(parse_suggestions(Some(&big)).is_empty());
        assert!(parse_suggestions(Some(&json!("x"))).is_empty());
        assert!(parse_suggestions(None).is_empty());
    }
}
