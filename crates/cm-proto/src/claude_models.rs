//! What an account's Claude Code offers wherever a person picks a model or an effort for it
//! (`docs/engines.md`): read from Claude Code itself, one list for each of the account's two
//! engines. Here too are the rules for what it may name that way, in place of a table of names:
//! a model or an effort that comes out later needs no new version of this app.

use cm_chat_proto::{ClaudeEngine, ModelChoice};
use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Parts of a version at most: more digits are something else.
const MAX_VERSION_PARTS: usize = 3;
const PREFIX: &str = "claude-";

/// `claude.models`: the list as last read, at once. One that is old is read again behind the
/// answer while the account runs, and `claude.modelsChanged` tells what came of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClaudeModelsQuery {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    /// Absent for the one the account works with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub engine: Option<ClaudeEngine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeModels {
    pub instance: InstanceId,
    pub engine: ClaudeEngine,
    /// What Claude Code lists, in its order, then its earlier models (`isOlder`). Never empty:
    /// before the first reading, the families' aliases without a version.
    pub models: Vec<ModelChoice>,
    /// The full name of the model Claude Code picks when a conversation names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_model: Option<String>,
    /// When Claude Code last said so; absent before the first reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub read_at: Option<Timestamp>,
}

/// Words Claude Code takes for an effort that are no level: `auto` leaves it to the model, and
/// `ultracode` is a setting with a command of its own.
const NOT_EFFORTS: [&str; 2] = ["auto", "ultracode"];

/// Whether `effort` may be passed on as an effort: one lower-case word, never an option. Which
/// ones a model takes is Claude Code's to say.
pub fn is_effort_word(effort: &str) -> bool {
    cm_chat_proto::is_level_name(effort) && !NOT_EFFORTS.contains(&effort)
}

/// What a person calls a Claude model: `claude-opus-5-6` is `Opus 5.6` and the alias `haiku` is
/// `Haiku`, whatever comes after the family (a date, a provider's own version, `[1m]`). `None`
/// for a name that is not built so. `modelName` of `modelCatalog.ts` is the same rule, held to
/// `tests/fixtures/claude_model_names.json`.
pub fn claude_model_name(id: &str) -> Option<String> {
    let id = id.trim().to_ascii_lowercase();
    let id = id.split(['[', '@', ':']).next().unwrap_or_default();
    let Some(at) = id.find(PREFIX) else {
        let is_alias = !id.is_empty()
            && id.bytes().all(|byte| byte.is_ascii_lowercase())
            && !matches!(id, "default" | "auto" | "inherit");
        return is_alias.then(|| capitalized(id));
    };
    let (mut words, mut version, mut after) = (Vec::new(), Vec::new(), Vec::new());
    for part in id[at + PREFIX.len()..].split('-') {
        if part.bytes().all(|byte| byte.is_ascii_lowercase()) && !part.is_empty() {
            match part {
                "latest" => {}
                _ if version.is_empty() => words.push(capitalized(part)),
                _ => after.push(capitalized(part)),
            }
        } else if (1..=2).contains(&part.len())
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && version.len() < MAX_VERSION_PARTS
        {
            version.push(part);
        } else {
            // A date, or a provider's own version (`v1`): nothing after it names the model.
            break;
        }
    }
    if words.is_empty() {
        // The older order: `claude-3-5-sonnet`.
        words = std::mem::take(&mut after);
    }
    if words.is_empty() {
        return None;
    }
    if !version.is_empty() {
        words.push(version.join("."));
    }
    words.append(&mut after);
    Some(words.join(" "))
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_ascii_uppercase().to_string() + letters.as_str()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_are_named_by_one_rule() {
        let names: Vec<(String, Option<String>)> =
            serde_json::from_str(include_str!("../tests/fixtures/claude_model_names.json"))
                .unwrap();
        assert!(names.len() > 10);
        for (id, name) in names {
            assert_eq!(claude_model_name(&id), name, "{id}");
        }
    }

    #[test]
    fn an_effort_is_one_plain_word() {
        for effort in ["low", "xhigh", "max", "ultra", "max2", "extra-high"] {
            assert!(is_effort_word(effort), "{effort}");
        }
        for not in [
            "",
            "--model",
            "-x",
            "High",
            "a b",
            "2x",
            "x".repeat(21).as_str(),
        ] {
            assert!(!is_effort_word(not), "{not}");
        }
        for other in ["auto", "ultracode"] {
            assert!(!is_effort_word(other), "{other}");
        }
    }
}
