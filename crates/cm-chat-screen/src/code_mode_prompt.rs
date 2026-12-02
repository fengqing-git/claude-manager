//! Claude Code's question whether to turn on Code Mode (2.1.333), which it asks before anything
//! else where `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE` is set and nobody agreed to it in that account
//! yet: titled `Code Mode (experimental)`, its options unnumbered, `No, start without it` first
//! and the cursor on it, then `Yes, turn on Code Mode`. It is the person's to answer; the daemon
//! only sees that it is there.

use crate::js_text;

/// The rows read: the options, and what may stand under them.
pub const TAIL_ROWS: usize = 40;

const OPTIONS: [&str; 2] = ["No, start without it", "Yes, turn on Code Mode"];

fn is_option(row: &str, option: &str) -> bool {
    let row = js_text::trim(js_text::trim(row).trim_matches('│'));
    let row = row.strip_prefix('❯').map_or(row, js_text::trim);
    row == option || row.split_once(". ").is_some_and(|(_, rest)| rest == option)
}

/// Whether `screen` shows the question: both its options, each on a row of its own.
pub fn is_shown(screen: &str) -> bool {
    OPTIONS
        .iter()
        .all(|option| screen.split('\n').any(|row| is_option(row, option)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_known_by_both_its_options() {
        let shown = "Code Mode (experimental)\n\nA session that you start in Code Mode can be \
                     resumed only with Code Mode on.\n\n ❯ No, start without it\n   Yes, turn on \
                     Code Mode\n\n Enter to confirm · Esc to start without it";
        assert!(is_shown(shown));
        assert!(is_shown(
            "│ ❯ 1. No, start without it │\n│   2. Yes, turn on Code Mode │"
        ));
        assert!(!is_shown(
            "⏺ Choose No, start without it, or Yes, turn on Code Mode."
        ));
        assert!(!is_shown(" ❯ No, start without it"));
    }
}
