//! The models and reasoning efforts a helper offers, as the helper itself lists them: Codex's
//! `model/list`, Claude Code's `initialize` answer. What they print is untrusted and bounded;
//! of Claude Code's answer only `models` is read (it also names the account). Checking a
//! choice of model and effort against such a list.

use cm_proto::{AgentModel, AgentTier, is_effort_word};
use serde_json::{Value, json};

use super::stream;

const MAX_MODELS: usize = 64;
const MAX_EFFORTS: usize = 16;
const MAX_LABEL_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 200;
const MAX_TIERS: usize = 8;
const MAX_TIER_CHARS: usize = 32;
/// Claude Code's own default, which it takes as no `--model` at all.
pub(crate) const CLAUDE_DEFAULT: &str = "default";
/// What Claude Code runs with to say what it offers ([`claude_request`]): without the user's MCP
/// servers and without keeping a conversation. It uses no model.
pub(crate) const CLAUDE_ASK: [&str; 8] = [
    "-p",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--strict-mcp-config",
    "--no-session-persistence",
];
const CLAUDE_REQUEST: &str = "cm-models";

/// Codex's `model/list` result: `data[]` with `id`, `displayName`, `description`, `hidden`,
/// `supportedReasoningEfforts[].reasoningEffort`, `defaultReasoningEffort`, `isDefault`.
pub(super) fn codex(result: &Value) -> Vec<AgentModel> {
    items(result.get("data"))
        .filter(|item| item.get("hidden").and_then(Value::as_bool) != Some(true))
        .filter_map(|item| {
            let efforts = items(item.get("supportedReasoningEfforts"))
                .filter_map(|effort| effort.get("reasoningEffort").and_then(Value::as_str));
            let found = model(
                item.get("id")?.as_str()?,
                text(item, "displayName"),
                text(item, "description"),
                efforts,
                text(item, "defaultReasoningEffort"),
                item.get("isDefault").and_then(Value::as_bool) == Some(true),
            )?;
            Some(AgentModel {
                tiers: tiers(item),
                ..found
            })
        })
        .take(MAX_MODELS)
        .collect()
}

/// The one line Claude Code is asked with, on its standard input.
pub(crate) fn claude_request() -> Value {
    json!({
        "type": "control_request",
        "request_id": CLAUDE_REQUEST,
        "request": {"subtype": "initialize"}
    })
}

/// Its answer in a line it printed: what [`claude`] reads, or the error it says.
pub(crate) fn claude_answer(line: &Value) -> Option<Result<&Value, &Value>> {
    let response = line
        .get("response")
        .filter(|_| text(line, "type") == Some("control_response"))
        .filter(|response| text(response, "request_id") == Some(CLAUDE_REQUEST))?;
    Some(if text(response, "subtype") == Some("success") {
        Ok(response.get("response").unwrap_or(&Value::Null))
    } else {
        Err(response.get("error").unwrap_or(&Value::Null))
    })
}

/// A model of Claude Code's `initialize` answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ClaudeModel {
    /// `is_default` marks Claude Code's own choice, which is no model of its own.
    pub(crate) model: AgentModel,
    pub(crate) has_fast: bool,
}

/// Claude Code's `initialize` answer (`control_response.response.response`): `models[]` with
/// `value`, `resolvedModel`, `displayName`, `description`, `supportsEffort`,
/// `supportedEffortLevels`, `supportsFastMode`. Empty for a version that lists none.
pub(crate) fn claude(answer: &Value) -> Vec<ClaudeModel> {
    items(answer.get("models"))
        .filter_map(|item| {
            let id = item.get("value")?.as_str()?;
            let supports = item.get("supportsEffort").and_then(Value::as_bool) == Some(true);
            let efforts = items(item.get("supportedEffortLevels"))
                .filter(|_| supports)
                .filter_map(Value::as_str);
            let model = model(
                id,
                text(item, "displayName"),
                text(item, "description"),
                efforts,
                None,
                id == CLAUDE_DEFAULT,
            )?;
            let full = text(item, "resolvedModel").and_then(|id| super::limits::model(id).ok());
            Some(ClaudeModel {
                model: AgentModel {
                    model: full,
                    ..model
                },
                has_fast: item.get("supportsFastMode").and_then(Value::as_bool) == Some(true),
            })
        })
        .take(MAX_MODELS)
        .collect()
}

/// `agy models`: an `id<TAB>label` line per model, among others such as `Fetching available
/// models...`. Every model takes the efforts in `agy --help`'s `--effort` line.
pub(super) fn antigravity(listed: &str, help: &str) -> Vec<AgentModel> {
    let efforts = antigravity_efforts(help);
    listed
        .lines()
        .filter_map(|line| {
            let (id, label) = line.split_once('\t')?;
            model(
                id.trim(),
                Some(label.trim()),
                None,
                efforts.iter().map(String::as_str),
                None,
                false,
            )
        })
        .take(MAX_MODELS)
        .collect()
}

/// The levels `--effort` lists in parentheses, such as `(low|medium|high|xhigh|max)`.
fn antigravity_efforts(help: &str) -> Vec<String> {
    let Some(line) = help
        .lines()
        .find(|line| line.trim_start().starts_with("--effort"))
    else {
        return Vec::new();
    };
    let Some(levels) = line
        .rsplit_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(levels, _)| levels)
    else {
        return Vec::new();
    };
    levels
        .split('|')
        .map(str::trim)
        .filter(|level| is_effort_word(level))
        .take(MAX_EFFORTS)
        .map(str::to_owned)
        .collect()
}

fn items(value: Option<&Value>) -> impl Iterator<Item = &Value> {
    value.and_then(Value::as_array).into_iter().flatten()
}

fn text<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item.get(key).and_then(Value::as_str)
}

/// One model, or `None` when its id could not be passed on as an argument.
fn model<'a>(
    id: &str,
    label: Option<&str>,
    description: Option<&str>,
    efforts: impl Iterator<Item = &'a str>,
    default_effort: Option<&str>,
    is_default: bool,
) -> Option<AgentModel> {
    let id = super::limits::model(id).ok()?;
    let row = row_of(id, label, description, efforts, default_effort, is_default);
    Some(row)
}

/// One model of a catalog CLI's list, whose ids name a provider too.
pub(super) fn cli_model<'a>(
    id: &str,
    label: Option<&str>,
    efforts: impl Iterator<Item = &'a str>,
) -> Option<AgentModel> {
    let id = super::limits::cli_model(id).ok()?;
    Some(row_of(id, label, None, efforts, None, false))
}

fn row_of<'a>(
    id: String,
    label: Option<&str>,
    description: Option<&str>,
    efforts: impl Iterator<Item = &'a str>,
    default_effort: Option<&str>,
    is_default: bool,
) -> AgentModel {
    let efforts: Vec<String> = efforts
        .filter(|effort| is_effort_word(effort))
        .take(MAX_EFFORTS)
        .map(str::to_owned)
        .collect();
    let default_effort = default_effort
        .filter(|effort| efforts.iter().any(|known| known == effort))
        .map(str::to_owned);
    AgentModel {
        label: label
            .map(|label| stream::clean(label, MAX_LABEL_CHARS))
            .filter(|label| !label.is_empty())
            .unwrap_or_else(|| id.clone()),
        id,
        model: None,
        description: description
            .map(|description| stream::clean(description, MAX_DESCRIPTION_CHARS))
            .filter(|description| !description.is_empty()),
        efforts,
        default_effort,
        tiers: Vec::new(),
        is_default,
    }
}

/// The speeds Codex lists for a model, in its order.
fn tiers(item: &Value) -> Vec<AgentTier> {
    items(item.get("serviceTiers"))
        .filter_map(|tier| {
            let id = text(tier, "id").filter(|id| is_tier(id))?;
            let label = text(tier, "name")
                .map(|name| stream::clean(name, MAX_LABEL_CHARS))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| id.to_owned());
            let description = text(tier, "description")
                .map(|description| stream::clean(description, MAX_DESCRIPTION_CHARS))
                .filter(|description| !description.is_empty());
            Some(AgentTier {
                id: id.to_owned(),
                label,
                description,
            })
        })
        .take(MAX_TIERS)
        .collect()
}

/// Whether `tier` may be passed on as a service tier: a plain word, never an option.
pub(crate) fn is_tier(tier: &str) -> bool {
    !tier.is_empty()
        && tier.len() <= MAX_TIER_CHARS
        && tier
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// The row `id` names: by its own id, or by the full name of the model it stands for.
fn row<'a>(models: &'a [AgentModel], id: &str) -> Option<&'a AgentModel> {
    let stands_for = |known: &&AgentModel| known.model.as_deref() == Some(id);
    let mut named = models.iter().filter(|known| !known.is_default);
    models
        .iter()
        .find(|known| known.id == id)
        .or_else(|| named.find(stands_for))
        .or_else(|| models.iter().find(stands_for))
}

/// Whether `model` (or the default one, when none is given) is in `models` and takes `effort`.
pub(super) fn check(
    models: &[AgentModel],
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(), String> {
    let chosen = match model {
        Some(id) => Some(row(models, id).ok_or_else(|| {
            format!(
                "{} is not one of its models: {}",
                stream::clean(id, 60),
                names(models.iter().map(|known| known.id.as_str()))
            )
        })?),
        None => models.iter().find(|known| known.is_default),
    };
    let Some(effort) = effort else {
        return Ok(());
    };
    let efforts: Vec<&str> = match chosen {
        Some(chosen) => chosen.efforts.iter().map(String::as_str).collect(),
        // No default model is known: any effort one of its models takes.
        None => models
            .iter()
            .flat_map(|known| known.efforts.iter().map(String::as_str))
            .collect(),
    };
    let what = chosen.map_or("its models", |chosen| chosen.id.as_str());
    if efforts.contains(&effort) {
        Ok(())
    } else if efforts.is_empty() {
        Err(format!(
            "{what} takes no reasoning effort; leave effort out"
        ))
    } else {
        Err(format!(
            "{} is not an effort {what} takes: {}",
            stream::clean(effort, 30),
            names(efforts.iter().copied())
        ))
    }
}

fn names<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let listed: Vec<&str> = names.take(MAX_MODELS).collect();
    if listed.is_empty() {
        "none".to_owned()
    } else {
        listed.join(", ")
    }
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
