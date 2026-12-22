//! The models a catalog CLI says it has. What it prints is untrusted and bounded: of a model
//! only its id, its name and the names of its efforts are read, and one whose id could not be
//! passed on as an argument is left out.

use std::collections::HashSet;

use cm_proto::AgentModel;
use serde_json::Value;

use super::Cli;
use crate::team::models;

/// The most models kept: some CLIs list every model of every provider they know.
const MAX_LISTED: usize = 3000;

/// Efforts by how much a model thinks. One not among them comes after them.
const BY_DEPTH: &[&str] = &[
    "none", "off", "minimal", "low", "medium", "high", "xhigh", "max", "ultra",
];

/// The command that lists a CLI's models without using any, and how to read what it prints.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct List {
    pub(crate) args: &'static [&'static str],
    pub(crate) format: Format,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    /// One id per line and nothing else on it.
    Lines,
    /// Each id on a line of its own, then what there is to say of the model as JSON, whose
    /// `variants` are named by its efforts (`opencode models --verbose` up to 1.x).
    Details,
    /// Columns under the titles `provider  model  …  thinking  images` (`pi --list-models`).
    Table,
    /// Names under the title `MODEL`; one of the user's own models has its id,
    /// `provider/model`, in brackets after its name (`qodercli --list-models`).
    Names,
    /// JSON whose `models` have their id and name under these keys, and may say the `efforts`
    /// each takes and whether it is `available` (`amp models --json`).
    Json {
        id: &'static str,
        name: &'static str,
    },
}

/// A model as read, before it is checked.
#[derive(Debug, Default, PartialEq, Eq)]
struct Row {
    id: String,
    label: Option<String>,
    /// Its own efforts; `None` when the list does not say them.
    efforts: Option<Vec<String>>,
}

impl Cli {
    /// The models in what its list command `printed`, each once and in its order, with the
    /// usual efforts where the list does not say a model's own.
    pub(crate) fn listed(&self, printed: &str) -> Vec<AgentModel> {
        let Some(list) = &self.choices.list else {
            return Vec::new();
        };
        let rows = match list.format {
            Format::Lines => lines(printed),
            Format::Details => details(printed),
            Format::Table => table(printed),
            Format::Names => names(printed),
            Format::Json { id, name } => json(printed, id, name),
        };
        let usual = self.choices.effort.as_ref().map(|effort| effort.levels);
        let mut seen = HashSet::new();
        rows.into_iter()
            .filter(|row| seen.insert(row.id.clone()))
            .filter_map(|row| {
                let efforts: Vec<&str> = match (usual, &row.efforts) {
                    (None, _) => Vec::new(),
                    (Some(usual), None) => usual.to_vec(),
                    (Some(_), Some(own)) => own.iter().map(String::as_str).collect(),
                };
                models::cli_model(&row.id, row.label.as_deref(), efforts.into_iter())
            })
            .take(MAX_LISTED)
            .collect()
    }
}

/// A line that is an id: a message has spaces in it.
fn id_of(line: &str) -> Option<&str> {
    let line = line.trim_end();
    (!line.is_empty() && !line.contains(char::is_whitespace)).then_some(line)
}

fn lines(printed: &str) -> Vec<Row> {
    printed
        .lines()
        .filter_map(id_of)
        .map(|id| Row {
            id: id.to_owned(),
            ..Row::default()
        })
        .collect()
}

/// One whose details are cut off or are no JSON is known by its id alone.
fn details(printed: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut rest = printed;
    while !rest.is_empty() {
        let (line, after) = rest.split_once('\n').unwrap_or((rest, ""));
        rest = after;
        let Some(id) = id_of(line) else {
            continue;
        };
        let mut row = Row {
            id: id.to_owned(),
            ..Row::default()
        };
        if rest.starts_with('{') {
            let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            if let Some(Ok(said)) = values.next() {
                rest = &rest[values.byte_offset()..];
                row.label = said["name"].as_str().map(str::to_owned);
                row.efforts = said["variants"].as_object().map(|variants| {
                    let names = variants.keys().map(String::as_str);
                    by_depth(names)
                });
            }
        }
        rows.push(row);
    }
    rows
}

/// What is printed before the titles is no part of it. A model that does not think has no
/// efforts.
fn table(printed: &str) -> Vec<Row> {
    let mut lines = printed
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .skip_while(|cells| !cells.starts_with(&["provider", "model"]));
    let Some(titles) = lines.next() else {
        return Vec::new();
    };
    let thinking = titles.iter().position(|title| *title == "thinking");
    lines
        .filter(|cells| cells.len() == titles.len())
        .map(|cells| Row {
            id: format!("{}/{}", cells[0], cells[1]),
            label: None,
            efforts: thinking.and_then(|at| (cells[at] == "no").then(Vec::new)),
        })
        .collect()
}

/// A long id is cut off in the list; its name does then.
fn names(printed: &str) -> Vec<Row> {
    printed
        .lines()
        .map(str::trim)
        .skip_while(|line| *line != "MODEL")
        .skip(1)
        .map(|line| {
            let named = line
                .strip_suffix(')')
                .and_then(|line| line.rsplit_once(" ("))
                .filter(|(_, id)| id.contains('/'));
            let (name, id) = named.unwrap_or((line, line));
            Row {
                id: if id.ends_with('…') { name } else { id }.to_owned(),
                label: Some(name.to_owned()),
                efforts: None,
            }
        })
        .collect()
}

fn json(printed: &str, id: &str, name: &str) -> Vec<Row> {
    let said: Value = serde_json::from_str(printed).unwrap_or_default();
    let models = said["models"].as_array().into_iter().flatten();
    models
        .filter(|model| model["available"] != false)
        .filter_map(|model| {
            let efforts = model["efforts"].as_array();
            Some(Row {
                id: model[id].as_str()?.to_owned(),
                label: model[name].as_str().map(str::to_owned),
                efforts: efforts.map(|own| by_depth(own.iter().filter_map(Value::as_str))),
            })
        })
        .collect()
}

fn by_depth<'a>(efforts: impl Iterator<Item = &'a str>) -> Vec<String> {
    let depth = |effort: &str| BY_DEPTH.iter().position(|known| *known == effort);
    let mut efforts: Vec<String> = efforts.map(str::to_owned).collect();
    efforts.sort_by_key(|effort| depth(effort).unwrap_or(BY_DEPTH.len()));
    efforts
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn row(id: &str, label: Option<&str>, efforts: Option<&[&str]>) -> Row {
        Row {
            id: id.to_owned(),
            label: label.map(str::to_owned),
            efforts: efforts.map(|own| own.iter().map(|&effort| effort.to_owned()).collect()),
        }
    }

    #[test]
    fn a_line_with_a_space_is_a_message() {
        assert_eq!(
            lines("anthropic/claude-sonnet-5-5\r\n\nNo update found.\nollama/gpt-oss:120b"),
            [
                row("anthropic/claude-sonnet-5-5", None, None),
                row("ollama/gpt-oss:120b", None, None),
            ]
        );
    }

    #[test]
    fn details_say_a_models_name_and_its_own_efforts() {
        let printed = r#"opencode/big-pickle
{
  "id": "big-pickle",
  "name": "Big Pickle",
  "limit": {
    "context": 200000
  },
  "variants": {}
}
anthropic/claude-sonnet-5-5
{
  "id": "claude-sonnet-5-5",
  "name": "Claude Sonnet 5.5",
  "headers": {
    "x-api-key": "not-read"
  },
  "variants": {
    "deep": {},
    "max": { "effort": "max" },
    "high": { "effort": "high" },
    "low": { "effort": "low" }
  }
}
plain/model
cut/off
{
  "id": "off",
  "variants": {
    "high": {
"#;
        assert_eq!(
            details(printed)[..4],
            [
                row("opencode/big-pickle", Some("Big Pickle"), Some(&[])),
                row(
                    "anthropic/claude-sonnet-5-5",
                    Some("Claude Sonnet 5.5"),
                    Some(&["low", "high", "max", "deep"])
                ),
                row("plain/model", None, None),
                row("cut/off", None, None),
            ]
        );
    }

    #[test]
    fn a_table_begins_at_its_titles() {
        let printed = "Installing npm:example ...\n\
                       provider   model             context  max-out  thinking  images\n\
                       anthropic  claude-haiku-4-5  200K     64K      yes       yes   \n\
                       ollama     qwen3-coder:30b   256K     32.8K    no        no    \n\
                       \n\
                       a line of something else\n";
        assert_eq!(
            table(printed),
            [
                row("anthropic/claude-haiku-4-5", None, None),
                row("ollama/qwen3-coder:30b", None, Some(&[])),
            ]
        );
        assert_eq!(table("No models available. Use /login to log in\n"), []);
    }

    #[test]
    fn json_leaves_out_what_the_account_cannot_use() {
        let printed = r#"{
  "startModel": "openai/gpt-6-astra",
  "models": [
    {
      "id": "openai/gpt-6-astra",
      "name": "GPT-6 Astra",
      "defaultEffort": "medium",
      "efforts": ["high", "low", "medium"],
      "available": true
    },
    { "id": "example/plain", "efforts": [] },
    { "id": "example/blocked", "available": false, "unavailableReason": "blocked" },
    { "name": "No id" }
  ]
}
"#;
        assert_eq!(
            json(printed, "id", "name"),
            [
                row(
                    "openai/gpt-6-astra",
                    Some("GPT-6 Astra"),
                    Some(&["low", "medium", "high"])
                ),
                row("example/plain", None, Some(&[])),
            ]
        );
        assert_eq!(json("Not logged in.", "id", "name"), []);
        let printed = r#"{"models":[{"model_name":"Sonnet","model_id":"claude-sonnet-4.6"}]}"#;
        assert_eq!(
            json(printed, "model_id", "model_name"),
            [row("claude-sonnet-4.6", Some("Sonnet"), None)]
        );
    }

    #[test]
    fn a_users_own_model_is_called_by_its_id() {
        let printed = "MODEL\nAuto\nQwen4-Max (Preview)\nMine (deepseek/deepseek-v4-pro)\n\
                       Long (openrouter/a-name-that-goes-on-and-on…)\n";
        assert_eq!(
            names(printed),
            [
                row("Auto", Some("Auto"), None),
                row("Qwen4-Max (Preview)", Some("Qwen4-Max (Preview)"), None),
                row("deepseek/deepseek-v4-pro", Some("Mine"), None),
                row("Long", Some("Long"), None),
            ]
        );
    }
}
