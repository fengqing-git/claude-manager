//! `modeFooter.ts`: the permission mode the footer under the prompt box says.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

/// The rows `modeControl.ts` reads the footer from.
pub const TAIL_ROWS: usize = 6;

/// `ChatMode` of `chatModel.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatMode {
    Default,
    AcceptEdits,
    Plan,
    Auto,
    Bypass,
    DontAsk,
}

// JS `/i` without `u` folds ASCII only, as `(?i-u:)` does.
static FOOTERS: LazyLock<Vec<(Regex, ChatMode)>> = LazyLock::new(|| {
    [
        (r"(?i-u:accept edits on)", ChatMode::AcceptEdits),
        (r"(?i-u:plan mode on)", ChatMode::Plan),
        (r"(?i-u:auto mode on)", ChatMode::Auto),
        (r"(?i-u:bypass permissions on)", ChatMode::Bypass),
        // Only a class outside `(?-u:)` may hold the curly apostrophe.
        (r"(?i-u:don)['’](?i-u:t ask on)", ChatMode::DontAsk),
        (r"(?i-u:manual mode on)", ChatMode::Default),
        (r"(?i-u:\? for shortcuts)", ChatMode::Default),
    ]
    .into_iter()
    .map(|(pattern, mode)| (js_text::regex(pattern), mode))
    .collect()
});

/// The prompt box's lower edge: the footer is what comes after it.
static RULE: LazyLock<Regex> = LazyLock::new(|| js_text::regex(r"^[{S}]*─{8,}[{S}]*$"));

/// `parseMode`: `None` when no footer says, such as while a menu or dialog takes its place.
pub fn parse_mode(screen: &str) -> Option<ChatMode> {
    let lines: Vec<&str> = screen.split('\n').collect();
    let after_rule = lines
        .iter()
        .rposition(|line| RULE.is_match(line))
        .map_or(0, |rule| rule + 1);
    let footer = lines[after_rule..].join("\n");
    FOOTERS
        .iter()
        .find(|(pattern, _)| pattern.is_match(&footer))
        .map(|&(_, mode)| mode)
}

/// Whether a `Screen::fresh_tail` holds the prompt box's lower edge. Then it holds the whole
/// footer, and `parse_mode` concludes on it what it would on the whole tail, however the rows
/// above read. The mock CLI's rounded box has no such edge: there only a whole tail will do.
pub fn is_fresh_enough(fresh: &str) -> bool {
    fresh.split('\n').any(|line| RULE.is_match(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule() -> String {
        "─".repeat(40)
    }

    fn screen(footer: &str, input: &str) -> String {
        [rule().as_str(), &format!("❯ {input}"), &rule(), footer].join("\n")
    }

    #[test]
    fn reads_each_footer_under_the_prompt_box() {
        for (footer, mode) in [
            (
                "  ⏵⏵ accept edits on (shift+tab to cycle)",
                ChatMode::AcceptEdits,
            ),
            ("  ⏸ plan mode on (shift+tab to cycle)", ChatMode::Plan),
            (
                "  ⏵⏵ auto mode on (shift+tab to cycle) · ← for agents ◐ medium · /effort",
                ChatMode::Auto,
            ),
            (
                "  ⏵⏵ bypass permissions on (shift+tab to cycle)",
                ChatMode::Bypass,
            ),
            ("  ⏵⏵ don't ask on (shift+tab to cycle)", ChatMode::DontAsk),
            (
                "  ⏵⏵ don't ask on (shift+tab to cycle) · esc to interrupt · ← for agents",
                ChatMode::DontAsk,
            ),
            ("  ⏵⏵ don't ask on · esc to interrupt …", ChatMode::DontAsk),
            ("  ⏵⏵ don’t ask on (shift+tab to cycle)", ChatMode::DontAsk),
            ("  ⏸ manual mode on · ? for shortcuts", ChatMode::Default),
            ("  ? for shortcuts", ChatMode::Default),
        ] {
            assert_eq!(parse_mode(&screen(footer, "hello")), Some(mode), "{footer}");
        }
    }

    #[test]
    fn reads_only_what_is_under_the_prompt_box() {
        assert_eq!(
            parse_mode(&screen("  ⏸ manual mode on", "turn plan mode on please")),
            Some(ChatMode::Default)
        );
        let rule = rule();
        let quoted = ["plan mode on, as asked", &rule, "❯ ", &rule, ""].join("\n");
        assert_eq!(parse_mode(&quoted), None);
    }

    #[test]
    fn says_nothing_when_no_footer_does() {
        assert_eq!(parse_mode(""), None);
        assert_eq!(
            parse_mode(&screen("  /model   Choose a model", "hello")),
            None
        );
        // Asked at a start, in the footer's place.
        let offer = [
            "  ❯ Yes, set auto mode as my default permission mode",
            "    No, keep don't ask",
            "",
            "  enter to confirm · esc to decline",
        ];
        assert_eq!(parse_mode(&screen(&offer.join("\n"), "")), None);
    }

    #[test]
    fn still_reads_a_footer_when_the_box_edge_is_out_of_view() {
        assert_eq!(
            parse_mode("  ⏵⏵ accept edits on (shift+tab to cycle)"),
            Some(ChatMode::AcceptEdits)
        );
    }

    // The screens modeControl.test.ts draws for each mode, under a 60-column rule.
    #[test]
    fn reads_the_footers_the_mode_switch_is_tested_with() {
        let rule = "─".repeat(60);
        for (label, mode) in [
            ("⏸ manual mode on · ? for shortcuts", ChatMode::Default),
            (
                "⏵⏵ accept edits on (shift+tab to cycle)",
                ChatMode::AcceptEdits,
            ),
            ("⏸ plan mode on (shift+tab to cycle)", ChatMode::Plan),
            (
                "⏵⏵ auto mode on (shift+tab to cycle) · ← for agents",
                ChatMode::Auto,
            ),
            (
                "⏵⏵ bypass permissions on (shift+tab to cycle)",
                ChatMode::Bypass,
            ),
        ] {
            let screen = [rule.as_str(), "❯ ", &rule, &format!("  {label}")].join("\n");
            assert_eq!(parse_mode(&screen), Some(mode), "{label}");
        }
        assert_eq!(
            parse_mode(""),
            None,
            "an unreadable terminal reads as no mode"
        );
    }

    #[test]
    fn tries_the_patterns_in_order_not_by_position() {
        // "manual mode on" comes first in the text, but accept edits is tried first.
        assert_eq!(
            parse_mode("manual mode on · accept edits on"),
            Some(ChatMode::AcceptEdits)
        );
        assert_eq!(parse_mode("ACCEPT EDITS ON"), Some(ChatMode::AcceptEdits));
        // U+017F folds to `s` in Unicode, not in a JS `/i` pattern.
        assert_eq!(parse_mode("bypaſs permissions on"), None);
    }
}
