//! Where a slash command lands when a phone sends it, by the table the computer's own app reads
//! too (`slash_routes.json`, `apps/desktop/src/features/claudeChat/slashRoutes.ts`): one the
//! app answers in its own view, one that opens a screen of Claude Code's in the terminal, or one
//! that goes to the conversation.

use std::collections::HashMap;
use std::sync::LazyLock;

use cm_remote::api::SlashRoute;
use serde::Deserialize;

const TABLE: &str = include_str!("slash_routes.json");

/// A view answers this one alone; with words after it Claude Code opens a screen of its own.
const SCREEN_WITH_WORDS: &str = "usage";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Table {
    /// Each name the app answers in its view, and which view; the phone has one of its own for
    /// each name.
    in_view: HashMap<String, String>,
    terminal_screens: Vec<String>,
    /// Those that open a screen only with nothing after the name: `/export notes.md` writes the
    /// file at once.
    terminal_screens_alone: Vec<String>,
}

/// Unreadable, every command counts as one that needs the terminal: a phone sends none.
static ROUTES: LazyLock<Option<Table>> = LazyLock::new(|| serde_json::from_str(TABLE).ok());

/// The route of command `name` (without its `/`), given with words where it takes any.
pub(crate) fn route_of(name: &str) -> SlashRoute {
    let Some(table) = ROUTES.as_ref() else {
        return SlashRoute::Terminal;
    };
    if table.in_view.contains_key(name) {
        return match name {
            "context" => SlashRoute::Context,
            "model" => SlashRoute::Model,
            "effort" => SlashRoute::Effort,
            "cost" => SlashRoute::Cost,
            "usage" => SlashRoute::Usage,
            // A view the phone has none of: it goes nowhere but the computer's terminal.
            _ => SlashRoute::Terminal,
        };
    }
    if table.terminal_screens.iter().any(|screen| screen == name) {
        SlashRoute::Terminal
    } else {
        SlashRoute::Conversation
    }
}

/// The route of a message, when it is a slash command as the chat contract takes one
/// (`is_slash_command`): its name runs to the first whitespace, and is read in any case, so
/// that no spelling of a screen gets past. One with no name goes to the conversation.
pub(crate) fn route_of_text(text: &str) -> Option<SlashRoute> {
    let rest = text.trim_start().strip_prefix('/')?;
    let name = rest.split(char::is_whitespace).next().unwrap_or_default();
    if name.is_empty() {
        return Some(SlashRoute::Conversation);
    }
    let is_alone = rest[name.len()..].trim().is_empty();
    let name = name.to_ascii_lowercase();
    let opens_screen = if is_alone {
        opens_alone(&name)
    } else {
        name == SCREEN_WITH_WORDS
    };
    if opens_screen {
        return Some(SlashRoute::Terminal);
    }
    Some(route_of(&name))
}

fn opens_alone(name: &str) -> bool {
    ROUTES.as_ref().is_some_and(|table| {
        table
            .terminal_screens_alone
            .iter()
            .any(|screen| screen == name)
    })
}

#[cfg(test)]
pub(crate) fn terminal_screens() -> Vec<String> {
    ROUTES
        .as_ref()
        .map(|table| table.terminal_screens.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shared_table_reads_and_holds_every_screen_of_the_terminal() {
        assert!(ROUTES.is_some(), "slash_routes.json reads");
        let screens = terminal_screens();
        assert_eq!(screens.len(), 42);
        for screen in &screens {
            assert_eq!(route_of(screen), SlashRoute::Terminal, "{screen}");
        }
    }

    #[test]
    fn sorts_a_message_as_the_computers_app_does() {
        assert_eq!(route_of_text("/config"), Some(SlashRoute::Terminal));
        assert_eq!(
            route_of_text("/mcp reconnect x"),
            Some(SlashRoute::Terminal)
        );
        assert_eq!(route_of_text("/effort high"), Some(SlashRoute::Effort));
        assert_eq!(route_of_text("/context"), Some(SlashRoute::Context));
        assert_eq!(route_of_text("/model"), Some(SlashRoute::Model));
        assert_eq!(route_of_text("/cost"), Some(SlashRoute::Cost));
        assert_eq!(route_of_text("/usage "), Some(SlashRoute::Usage));
        assert_eq!(route_of_text("/Usage week"), Some(SlashRoute::Terminal));
        assert_eq!(
            route_of_text("/compact keep the plan"),
            Some(SlashRoute::Conversation)
        );
        assert_eq!(
            route_of_text("/constructor"),
            Some(SlashRoute::Conversation)
        );
        assert_eq!(route_of_text("  /Config"), Some(SlashRoute::Terminal));
        assert_eq!(route_of_text("/LOGIN now"), Some(SlashRoute::Terminal));
        assert_eq!(route_of_text("/btw why?"), Some(SlashRoute::Terminal));
        assert_eq!(route_of_text("/copy"), Some(SlashRoute::Terminal));
        assert_eq!(route_of_text("/\tconfig"), Some(SlashRoute::Conversation));
        for alone in ["/export", "/Export  ", " /goal", "/fast\n"] {
            assert_eq!(route_of_text(alone), Some(SlashRoute::Terminal), "{alone}");
        }
        for worded in ["/export notes.md", "/goal ship it", "/fast on"] {
            assert_eq!(
                route_of_text(worded),
                Some(SlashRoute::Conversation),
                "{worded}"
            );
        }
        assert_eq!(route_of("goal"), SlashRoute::Conversation, "with words");
        assert_eq!(route_of_text("/"), Some(SlashRoute::Conversation));
        assert_eq!(route_of_text("fix the /tmp path"), None);
    }
}
