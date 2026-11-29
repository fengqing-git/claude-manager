//! `cm edit --launch-option ID=on|off`: the Claude Code launch options an account adds to its
//! new sessions. The daemon's catalog says which ids exist.

use cm_proto::{ClaudeLaunchOption, method};

use crate::app::{App, Failure};
use crate::i18n::Texts;

/// One `ID=on` or `ID=off`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    id: String,
    is_on: bool,
}

/// `_` in an id counts as `-`, so `code_mode=on` turns on `code-mode`.
fn parse(texts: Texts, text: &str) -> Result<Change, Failure> {
    let invalid = || Failure::Message(texts.format("launch_option.invalid", &[("value", &text)]));
    let (id, state) = text.split_once('=').ok_or_else(invalid)?;
    let is_on = match state.trim().to_ascii_lowercase().as_str() {
        "on" => true,
        "off" => false,
        _ => return Err(invalid()),
    };
    let id = id.trim().replace('_', "-");
    if !cm_model::is_launch_option_id(&id) {
        return Err(invalid());
    }
    Ok(Change { id, is_on })
}

/// What an option adds to a session, as a shell would read it: `NAME=value --flag`.
fn added(option: &ClaudeLaunchOption) -> String {
    option
        .env
        .iter()
        .map(|variable| format!("{}={}", variable.name, variable.value))
        .chain(option.flags.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The account's options after `changes`, or `None` when there are none. An id the daemon
/// does not offer may only be one the account already has (from a newer version).
pub(super) async fn changed(
    app: &mut App,
    current: &[String],
    changes: &[String],
) -> Result<Option<Vec<String>>, Failure> {
    if changes.is_empty() {
        return Ok(None);
    }
    let texts = app.texts();
    let changes = changes
        .iter()
        .map(|change| parse(texts, change))
        .collect::<Result<Vec<_>, _>>()?;
    let catalog = app.call::<method::ClaudeLaunchOptions>(()).await?;
    let texts = app.texts();
    let mut options = current.to_vec();
    for change in changes {
        let is_known =
            catalog.iter().any(|option| option.id == change.id) || current.contains(&change.id);
        if !is_known {
            let known: Vec<String> = catalog
                .iter()
                .map(|option| format!("{} ({})", option.id, added(option)))
                .collect();
            return Err(Failure::Message(texts.format(
                "launch_option.unknown",
                &[("option", &change.id), ("known", &known.join(", "))],
            )));
        }
        options.retain(|id| id != &change.id);
        if change.is_on {
            options.push(change.id);
        }
    }
    Ok(Some(cm_model::tidy_launch_options(options)))
}

#[cfg(test)]
mod tests {
    use cm_model::Language;

    use super::*;

    fn texts() -> Texts {
        Texts::new(Language::En)
    }

    #[test]
    fn changes_are_an_id_and_on_or_off() {
        assert_eq!(
            parse(texts(), "chrome=on").unwrap(),
            Change {
                id: "chrome".into(),
                is_on: true
            }
        );
        assert_eq!(
            parse(texts(), "skip-permissions=OFF").unwrap(),
            Change {
                id: "skip-permissions".into(),
                is_on: false
            }
        );
        assert_eq!(
            parse(texts(), "code_mode=on").unwrap(),
            Change {
                id: "code-mode".into(),
                is_on: true
            }
        );
        for invalid in [
            "chrome",
            "chrome=yes",
            "=on",
            "--chrome=on",
            "Chrome=on",
            "chrome=on=off",
            "_code=on",
            "code__mode=on",
        ] {
            let Err(Failure::Message(message)) = parse(texts(), invalid) else {
                panic!("{invalid} was accepted");
            };
            assert!(message.contains(invalid), "{message}");
        }
    }

    #[test]
    fn options_are_listed_by_what_they_add() {
        let option = |flags: &[&str], env: &[(&str, &str)]| ClaudeLaunchOption {
            id: "x".into(),
            flags: flags.iter().map(|flag| (*flag).to_owned()).collect(),
            env: env
                .iter()
                .map(|(name, value)| cm_proto::ClaudeLaunchVariable {
                    name: (*name).to_owned(),
                    value: (*value).to_owned(),
                })
                .collect(),
            decided_by: Vec::new(),
            is_for_print_mode: false,
            is_for_app: true,
            is_risky: false,
            is_experimental: false,
        };
        assert_eq!(added(&option(&["--chrome"], &[])), "--chrome");
        assert_eq!(
            added(&option(&[], &[("CLAUDE_CODE_EXPERIMENTAL_CODE_MODE", "1")])),
            "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1"
        );
        assert_eq!(added(&option(&["--a"], &[("B", "2")])), "B=2 --a");
    }
}
