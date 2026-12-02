//! Claude Code's folder trust prompt, which it shows before anything else in a folder nobody
//! told it to trust, and where its cursor is. The daemon answers it only for the
//! conversations the crew runs itself (`docs/crew.md`〈執行〉); an ordinary chat leaves it to the person.
//!
//! - 2.1.332 (`TrustDialog`): titled `Accessing workspace:`, asking "Quick safety check: Is this
//!   a project you created or one you trust? …", its options unnumbered with No first and the
//!   cursor on it: `No, exit` (or `No, continue without these permissions` when the folder
//!   declares permissions), then `Yes, I trust this folder`. It refuses keys for a moment after
//!   it opens.
//! - Older: "Do you trust the files in this folder?", `1. Yes, proceed` and `2. No, exit`.

use crate::js_text;

/// The rows read: the whole prompt with a folder's warnings above its options.
pub const TAIL_ROWS: usize = 40;

const CURRENT_QUESTION: &str = "Quick safety check:";
const CURRENT_TITLE: &str = "Accessing workspace:";
const OLD_QUESTION: &str = "Do you trust the files in this folder?";
const TRUST: [&str; 2] = ["Yes, I trust this folder", "Yes, proceed"];
const DECLINE: [&str; 2] = ["No, exit", "No, continue without these permissions"];

/// Which of the CLI's prompts it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustWording {
    /// 2.1.332's `Accessing workspace:`.
    Current,
    /// `Do you trust the files in this folder?`.
    Old,
}

/// The prompt as the screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustPrompt {
    pub wording: TrustWording,
    /// Its options as drawn, top down; none while they are not drawn yet.
    pub options: Vec<String>,
    /// The option the cursor (`❯`) is on, by index.
    pub cursor: Option<usize>,
}

impl TrustPrompt {
    /// The option that trusts the folder, by index.
    pub fn trust(&self) -> Option<usize> {
        self.options
            .iter()
            .position(|option| TRUST.contains(&option.as_str()))
    }

    /// Whether the cursor is on the option that trusts the folder.
    pub fn is_on_trust(&self) -> bool {
        self.cursor
            .is_some_and(|cursor| Some(cursor) == self.trust())
    }

    /// The arrow keys that take the cursor onto the option that trusts the folder, in order:
    /// none when it is there already; `None` when where either is cannot be told.
    pub fn moves_to_trust(&self) -> Option<Vec<&'static [u8]>> {
        let (cursor, trust) = (self.cursor?, self.trust()?);
        let key = if trust > cursor {
            crate::input::ARROW_DOWN
        } else {
            crate::input::ARROW_UP
        };
        Some(vec![key; cursor.abs_diff(trust)])
    }
}

/// A row without the box a prompt may be drawn in, nor the spaces around it.
fn unboxed(row: &str) -> &str {
    js_text::trim(js_text::trim(row).trim_matches('│'))
}

/// An option row's text and whether the cursor is on it; `None` for any other row.
fn option_of(row: &str) -> Option<(&str, bool)> {
    let row = unboxed(row);
    let (row, has_cursor) = match row.strip_prefix('❯') {
        Some(rest) => (js_text::trim(rest), true),
        None => (row, false),
    };
    let text = match row.split_once(". ") {
        Some((number, rest))
            if !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            js_text::trim(rest)
        }
        _ => row,
    };
    (TRUST.contains(&text) || DECLINE.contains(&text)).then_some((text, has_cursor))
}

/// The trust prompt `screen` shows, if it shows one: its question and the options under it.
pub fn trust_prompt(screen: &str) -> Option<TrustPrompt> {
    let rows: Vec<&str> = screen.split('\n').collect();
    let (asked, wording) = rows.iter().enumerate().find_map(|(index, row)| {
        let row = unboxed(row);
        if row.starts_with(CURRENT_QUESTION) || row == CURRENT_TITLE {
            Some((index, TrustWording::Current))
        } else if row.contains(OLD_QUESTION) {
            Some((index, TrustWording::Old))
        } else {
            None
        }
    })?;
    let mut options = Vec::new();
    let mut cursor = None;
    for (text, has_cursor) in rows[asked..].iter().filter_map(|row| option_of(row)) {
        if has_cursor {
            cursor = Some(options.len());
        }
        options.push(text.to_owned());
    }
    Some(TrustPrompt {
        wording,
        options,
        cursor,
    })
}

/// Whether a `Screen::fresh_tail` holds the prompt's question: then it holds everything under
/// it, its options too.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh.split('\n').any(|row| {
        let row = unboxed(row);
        row.starts_with(CURRENT_QUESTION) || row == CURRENT_TITLE || row.contains(OLD_QUESTION)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Screen;
    use crate::input::{ARROW_DOWN, ARROW_UP};

    fn rule() -> String {
        format!(" {}", "─".repeat(100))
    }

    /// 2.1.332's prompt at 100 columns, cursor on its first option, as the terminal shows it.
    fn current(cancel: &str, warnings: &[&str]) -> String {
        let mut rows = vec![
            rule(),
            " Accessing workspace:".to_owned(),
            String::new(),
            " /Volumes/Data/test".to_owned(),
            String::new(),
            " Quick safety check: Is this a project you created or one you trust? (Like your own code, a"
                .to_owned(),
            " well-known open source project, or work from your team). If not, take a moment to review"
                .to_owned(),
            " what's in this folder first.".to_owned(),
            String::new(),
            " Claude Code'll be able to read, edit, and execute files here.".to_owned(),
        ];
        rows.extend(warnings.iter().map(|warning| format!(" {warning}")));
        rows.extend([
            String::new(),
            " Security guide".to_owned(),
            String::new(),
            format!(" ❯ {cancel}"),
            "   Yes, I trust this folder".to_owned(),
            String::new(),
            " Enter to confirm · Esc to cancel".to_owned(),
        ]);
        rows.join("\n")
    }

    fn old() -> String {
        [
            "╭──────────────────────────────────────────────────────────────╮",
            "│                                                              │",
            "│ Do you trust the files in this folder?                       │",
            "│                                                              │",
            "│ /Volumes/Data/test                                           │",
            "│                                                              │",
            "│ Claude Code may read files in this folder. Reading untrusted │",
            "│ files may lead Claude Code to behave in unexpected ways.     │",
            "│                                                              │",
            "│ ❯ 1. Yes, proceed                                            │",
            "│   2. No, exit                                                │",
            "│                                                              │",
            "╰──────────────────────────────────────────────────────────────╯",
            "   Enter to confirm · Esc to exit",
        ]
        .join("\n")
    }

    #[test]
    fn reads_2_1_332s_prompt_with_the_cursor_on_no() {
        let prompt = trust_prompt(&current("No, exit", &[])).unwrap();
        assert_eq!(prompt.wording, TrustWording::Current);
        assert_eq!(prompt.options, ["No, exit", "Yes, I trust this folder"]);
        assert_eq!(prompt.cursor, Some(0));
        assert_eq!(prompt.trust(), Some(1));
        assert!(!prompt.is_on_trust());
        assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_DOWN]));
    }

    #[test]
    fn reads_it_for_a_folder_that_declares_permissions() {
        let screen = current(
            "No, continue without these permissions",
            &[
                "⚠ This folder pre-approves 2 tool permissions in .claude/settings.json:",
                "  Bash(npm test), Read",
                "These will apply without asking. Only proceed if you trust this configuration.",
            ],
        );
        let prompt = trust_prompt(&screen).unwrap();
        assert_eq!(
            prompt.options,
            [
                "No, continue without these permissions",
                "Yes, I trust this folder"
            ]
        );
        assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_DOWN]));
    }

    #[test]
    fn reads_the_old_prompt_whose_cursor_starts_on_yes() {
        let prompt = trust_prompt(&old()).unwrap();
        assert_eq!(prompt.wording, TrustWording::Old);
        assert_eq!(prompt.options, ["Yes, proceed", "No, exit"]);
        assert!(prompt.is_on_trust());
        assert_eq!(prompt.moves_to_trust(), Some(Vec::new()));
        // The fixture the remote chats replay, as the old CLI printed it.
        let printed =
            "\n Do you trust the files in this folder?\n ❯ 1. Yes, proceed\n   2. No, exit\n";
        assert!(trust_prompt(printed).unwrap().is_on_trust());
    }

    #[test]
    fn moves_up_when_yes_is_above_the_cursor() {
        let prompt = TrustPrompt {
            wording: TrustWording::Old,
            options: vec!["Yes, proceed".into(), "No, exit".into()],
            cursor: Some(1),
        };
        assert_eq!(prompt.moves_to_trust(), Some(vec![ARROW_UP]));
    }

    #[test]
    fn tells_a_prompt_still_drawing_or_drawn_otherwise_apart() {
        let half: String = current("No, exit", &[])
            .split('\n')
            .take(8)
            .collect::<Vec<_>>()
            .join("\n");
        let drawing = trust_prompt(&half).unwrap();
        assert!(drawing.options.is_empty());
        assert_eq!(drawing.moves_to_trust(), None, "nothing to move yet");
        let reworded = current("No, exit", &[]).replace("Yes, I trust this folder", "Trust it");
        let unknown = trust_prompt(&reworded).unwrap();
        assert_eq!(unknown.trust(), None);
        assert_eq!(unknown.moves_to_trust(), None);
        let no_cursor = current("No, exit", &[]).replace("❯", " ");
        assert_eq!(trust_prompt(&no_cursor).unwrap().moves_to_trust(), None);
    }

    #[test]
    fn finds_none_on_the_prompt_box_or_a_conversation_quoting_it() {
        let prompt = format!("{}\n ❯ \n{}\n  ? for shortcuts", rule(), rule());
        assert_eq!(trust_prompt(&prompt), None);
        let quoted = "> Is \"Yes, I trust this folder\" what it asks?\n No, exit is the other one";
        assert_eq!(trust_prompt(quoted), None);
    }

    #[test]
    fn reads_it_through_the_terminal_as_the_cli_draws_it() {
        let mut screen = Screen::new(100, 30).unwrap();
        let drawn = format!(
            "\u{1b}[H\u{1b}[2J{}",
            current("No, exit", &[]).replace('\n', "\r\n")
        );
        screen.feed(drawn.as_bytes());
        let tail = screen.tail(TAIL_ROWS);
        assert!(is_fresh_enough(&tail));
        assert_eq!(trust_prompt(&tail).unwrap().cursor, Some(0));
    }
}
