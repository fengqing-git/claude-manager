//! Claude Code's question whether to work with the `ANTHROPIC_API_KEY` that is set for it, which
//! it asks before it begins, once for each key (2.1.358): titled `Detected a custom API key in
//! your environment`, then the end of the key, `Do you want to use this API key?`, and its options
//! unnumbered, `Yes` above `No (recommended)`, the cursor on the second. It is the person's to
//! answer; the daemon only sees that it is there. The end of the key stays in the terminal:
//! nothing here gives it away.

use crate::js_text;

/// The rows read: the whole question where the terminal is narrow.
pub const TAIL_ROWS: usize = 40;

/// What it asks.
pub const QUESTION: &str = "Do you want to use this API key?";
/// What can be answered, top down.
pub const OPTIONS: [&str; 2] = ["Yes", "No (recommended)"];

/// What stands before the end of the key.
const KEY: &str = "ANTHROPIC_API_KEY: ";

/// A row without the box a question may be drawn in, nor the spaces around it.
fn unboxed(row: &str) -> &str {
    js_text::trim(js_text::trim(row).trim_matches('│'))
}

/// Whether `row` is `option`, and then whether the cursor is on it.
fn is_option(row: &str, option: &str) -> Option<bool> {
    let (row, has_cursor) = match row.strip_prefix('❯') {
        Some(rest) => (js_text::trim(rest), true),
        None => (row, false),
    };
    let is_it = row == option || row.split_once(". ").is_some_and(|(_, rest)| rest == option);
    is_it.then_some(has_cursor)
}

/// Which of [`OPTIONS`] the cursor is on, where `screen` shows the question.
pub fn api_key_prompt(screen: &str) -> Option<usize> {
    let rows: Vec<&str> = screen.split('\n').map(unboxed).collect();
    rows.windows(2).enumerate().find_map(|(at, pair)| {
        let on = [
            is_option(pair[0], OPTIONS[0])?,
            is_option(pair[1], OPTIONS[1])?,
        ];
        let cursor = on.iter().position(|has_cursor| *has_cursor)?;
        asks(&rows[..at]).then_some(cursor)
    })
}

/// Whether the last words of `rows` are the question, on as many rows as it takes.
fn asks(rows: &[&str]) -> bool {
    let words = rows
        .iter()
        .rev()
        .skip_while(|row| row.is_empty())
        .take_while(|row| !row.is_empty());
    let mut words: Vec<&str> = words.copied().collect();
    words.reverse();
    words.join(" ").ends_with(QUESTION)
}

/// Whether `screen` shows the question.
pub fn is_shown(screen: &str) -> bool {
    api_key_prompt(screen).is_some()
}

/// Whether the end of a key may stand in what `screen` shows, as it does beside the question.
pub fn names_key(screen: &str) -> bool {
    screen.contains(KEY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Screen;

    /// `text` from `column` on, each word moved to its place.
    fn placed(column: usize, text: &str) -> String {
        let mut at = column;
        let words = text.split(' ').map(|word| {
            let placed = format!("\u{1b}[{at}G{word}");
            at += word.chars().count() + 1;
            placed
        });
        words.collect()
    }

    /// What 2.1.358 printed, recorded `columns` wide with a made-up key, its paragraphs broken
    /// into rows as there.
    fn printed(columns: usize, title: &[&str], key: &[&str], asked: &[&str]) -> String {
        let row = |text: &&str| format!("{}\r\r\n", placed(3, text));
        let paragraph = |rows: &[&str]| rows.iter().map(row).collect::<String>() + "\r\r\n";
        format!(
            "\u{1b}7\u{1b}[r\u{1b}8\u{1b}[?25h\u{1b}[?25l\u{1b}[?2004h\u{1b}[?2031h\u{1b}[?1004h\r\r\n\
             \u{1b}[38;5;220m{}\u{1b}[39m\r\r\n\u{1b}[38;5;220m\u{1b}[1m{}\u{1b}[22m\u{1b}[39m{}{}\
             \u{1b}[5GYes\r\r\n\
             \u{1b}[3G\u{1b}[38;5;153m❯\u{1b}[5GNo\u{1b}[8G(\u{1b}[1mrecommended\u{1b}[22m)\u{1b}[39m\r\r\n\r\r\n\
             {}\u{1b}[2C\u{1b}[3A\u{1b}[>0q\u{1b}[?u\u{1b}]7501;?\u{7}\u{1b}[c",
            "─".repeat(columns),
            paragraph(title),
            paragraph(key),
            paragraph(asked),
            row(&"enter to confirm · esc to cancel"),
        )
    }

    fn shown(columns: u16, title: &[&str], key: &[&str], asked: &[&str]) -> String {
        let mut screen = Screen::new(columns, 40).unwrap();
        screen.feed(printed(usize::from(columns), title, key, asked).as_bytes());
        screen.tail(TAIL_ROWS)
    }

    fn wide() -> String {
        shown(
            120,
            &["Detected a custom API key in your environment"],
            &["ANTHROPIC_API_KEY: sk-ant-...xxxxxxxxxxxxxxxxxxxx"],
            &[QUESTION],
        )
    }

    #[test]
    fn reads_what_2_1_358_shows_at_any_width() {
        let narrow = shown(
            30,
            &["Detected a custom API key", "in your environment"],
            &["ANTHROPIC_API_KEY: sk-ant-", "...xxxxxxxxxxxxxxxxxxxx"],
            &["Do you want to use this", "API key?"],
        );
        for screen in [wide(), narrow] {
            assert_eq!(api_key_prompt(&screen), Some(1), "{screen}");
            assert!(is_shown(&screen) && names_key(&screen));
            let on_yes = screen
                .replace("    Yes", "  ❯ Yes")
                .replace("  ❯ No", "    No");
            assert_eq!(api_key_prompt(&on_yes), Some(0), "{on_yes}");
        }
    }

    /// As earlier ones drew their questions.
    #[test]
    fn reads_it_in_a_box_with_its_options_numbered() {
        let boxed = "│ Do you want to use this API key? │\n│                                  │\n\
                     │   1. Yes                         │\n│ ❯ 2. No (recommended)            │";
        assert_eq!(api_key_prompt(boxed), Some(1));
    }

    #[test]
    fn what_only_looks_like_it_is_no_question() {
        let half = wide();
        let half = half.split("    Yes").next().unwrap();
        assert!(!is_shown(half), "its options are not drawn yet");
        for other in [
            "⏺ Do you want to use this API key? Yes, or No (recommended).",
            " Do you want to use this API key?\n\n   Yes\n   No (recommended)",
            " Do you want to use this API key?\n\n ❯ Yes\n   No",
            " Do you want to use this folder?\n\n   Yes\n ❯ No (recommended)",
            "   Yes\n ❯ No (recommended)",
        ] {
            assert!(!is_shown(other), "{other}");
        }
        assert!(!names_key("Invalid API key · Fix external API key"));
    }
}
