//! The names a phone shows for Claude's models, where the computer has only a model's id: the
//! CLI reports the model a conversation runs on by its full id (`claude-opus-5-5`), and its own
//! menu by the rows it shows. Ids this table does not know keep their own spelling.

use cm_chat_proto::ModelChoice;

const FAMILIES: [(&str, &str); 4] = [
    ("opus", "Opus"),
    ("sonnet", "Sonnet"),
    ("haiku", "Haiku"),
    ("fable", "Fable"),
];
const LONG_CONTEXT: &str = "[1m]";

/// What a person calls the model `id`, or `None` when this table does not know it.
pub(crate) fn display_name(id: &str) -> Option<String> {
    let id = id.trim();
    let (base, is_long) = match id.strip_suffix(LONG_CONTEXT) {
        Some(base) => (base, true),
        None => (id, false),
    };
    let base = base.to_ascii_lowercase();
    let name = family(&base)
        .map(str::to_owned)
        .or_else(|| full_id(&base))?;
    Some(if is_long {
        format!("{name} (1M context)")
    } else {
        name
    })
}

/// `choice` with a name a person reads, when the computer had only its id.
pub(crate) fn named(choice: ModelChoice) -> ModelChoice {
    let ModelChoice {
        id,
        label,
        description,
    } = choice;
    let is_bare = label.trim().is_empty() || label.trim() == id;
    let label = match display_name(&id) {
        Some(name) if is_bare => name,
        _ if label.trim().is_empty() => id.clone(),
        _ => label,
    };
    ModelChoice {
        id,
        label,
        description,
    }
}

fn family(alias: &str) -> Option<&'static str> {
    FAMILIES
        .iter()
        .find(|(name, _)| *name == alias)
        .map(|(_, shown)| *shown)
}

/// `claude-<family>-<major>[-<minor>][-<date>]`, and the older `claude-<major>[-<minor>]-<family>
/// [-<date>]`.
fn full_id(id: &str) -> Option<String> {
    let rest = id.strip_prefix("claude-")?;
    let parts: Vec<&str> = rest.split('-').collect();
    let at = parts.iter().position(|part| family(part).is_some())?;
    let name = family(parts[at])?;
    let numbers: Vec<&str> = if at == 0 {
        parts[1..].to_vec()
    } else {
        parts[..at].to_vec()
    };
    let version: Vec<&str> = numbers
        .into_iter()
        .take_while(|part| is_version_part(part))
        .take(2)
        .collect();
    if version.is_empty() {
        return Some(name.to_owned());
    }
    Some(format!("{name} {}", version.join(".")))
}

/// A major or minor version: one or two digits, so a date (`20250514`) is not one.
fn is_version_part(part: &str) -> bool {
    (1..=2).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_models_the_cli_reports_by_id() {
        for (id, name) in [
            ("claude-opus-5-5", "Opus 5.5"),
            ("claude-sonnet-4-5-20250929", "Sonnet 4.5"),
            ("claude-opus-4-20250514", "Opus 4"),
            ("claude-haiku-4-5", "Haiku 4.5"),
            ("claude-3-5-sonnet-20241022", "Sonnet 3.5"),
            ("claude-3-opus-20240229", "Opus 3"),
            ("claude-fable-1", "Fable 1"),
            ("opus", "Opus"),
            ("Sonnet", "Sonnet"),
            ("sonnet[1m]", "Sonnet (1M context)"),
            ("claude-sonnet-4-5[1m]", "Sonnet 4.5 (1M context)"),
        ] {
            assert_eq!(display_name(id).as_deref(), Some(name), "{id}");
        }
    }

    #[test]
    fn leaves_ids_it_does_not_know_as_they_are() {
        for id in [
            "default",
            "gpt-5",
            "claude-",
            "claude-unknown-9",
            "",
            "[1m]",
        ] {
            assert_eq!(display_name(id), None, "{id}");
        }
        let kept = named(ModelChoice {
            id: "my-gateway-model".to_owned(),
            label: String::new(),
            description: None,
        });
        assert_eq!(kept.label, "my-gateway-model");
    }

    #[test]
    fn keeps_the_clis_own_words_and_fills_in_a_bare_id() {
        let menu_row = named(ModelChoice {
            id: "opus".to_owned(),
            label: "Opus (recommended)".to_owned(),
            description: Some("Most capable".to_owned()),
        });
        assert_eq!(menu_row.label, "Opus (recommended)");
        assert_eq!(menu_row.description.as_deref(), Some("Most capable"));
        let bare = named(ModelChoice {
            id: "claude-opus-5-5".to_owned(),
            label: "claude-opus-5-5".to_owned(),
            description: None,
        });
        assert_eq!(bare.label, "Opus 5.5");
    }
}
