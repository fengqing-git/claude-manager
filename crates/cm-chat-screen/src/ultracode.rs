//! `ultracodeControl.ts`: what the CLI's own words on screen say `/effort ultracode` did.

use std::sync::LazyLock;

use regex::Regex;

use crate::js_text;

/// The rows `ultracodeControl.ts` reads.
pub const TAIL_ROWS: usize = 200;
/// In UTF-16 code units, as JS counts.
const MAX_SENTENCE_UNITS: usize = 300;

static MESSAGE: LazyLock<Regex> = LazyLock::new(|| {
    js_text::regex(
        r"Ultracode (?:on \(this session only\)|off\.|needs[{S}]|isn['’]t available[{S}])",
    )
});

/// Box drawing, `⎿` and `❯`: where the CLI's frame takes over from a sentence with no full stop.
fn is_frame(character: char) -> bool {
    matches!(character, '\u{2500}'..='\u{257F}' | '⎿' | '❯')
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UltracodeOutcome {
    On,
    Off,
    Refused { sentence: String },
}

fn sentence_at(text: &str, start: usize) -> String {
    let window = js_text::utf16_prefix(&text[start..], MAX_SENTENCE_UNITS);
    let drawn = window.split(is_frame).next().unwrap_or_default();
    js_text::trim(js_text::first_sentence_end(drawn, false).unwrap_or(drawn)).to_owned()
}

/// `findOutcomes`: every outcome in text the CLI drew, which the terminal may have wrapped
/// anywhere, in order.
pub fn find_outcomes(screen: &str) -> Vec<UltracodeOutcome> {
    let text = js_text::collapse_spaces(screen);
    MESSAGE
        .find_iter(&text)
        .map(|found| {
            if found.as_str().starts_with("Ultracode on") {
                UltracodeOutcome::On
            } else if found.as_str().starts_with("Ultracode off") {
                UltracodeOutcome::Off
            } else {
                UltracodeOutcome::Refused {
                    sentence: sentence_at(&text, found.start()),
                }
            }
        })
        .collect()
}

/// `parseUltracodeOutcome`: the last outcome in the text.
pub fn parse_ultracode_outcome(screen: &str) -> Option<UltracodeOutcome> {
    find_outcomes(screen).pop()
}

/// Any `Screen::fresh_tail` will do: an outcome that starts in it reads whole, as the text after
/// it is fresh too. Older outcomes above it are left out, so compare `new_outcome` only between
/// readings of the same kind, both fresh or both whole, since the same resize.
pub fn is_fresh_enough(_fresh: &str) -> bool {
    true
}

fn is_same(first: Option<&UltracodeOutcome>, second: Option<&UltracodeOutcome>) -> bool {
    match (first, second) {
        (
            Some(UltracodeOutcome::Refused { sentence: one }),
            Some(UltracodeOutcome::Refused { sentence: other }),
        ) => one == other,
        _ => first.map(std::mem::discriminant) == second.map(std::mem::discriminant),
    }
}

/// `newOutcome`: the outcome drawn since `before` was found. Repeating a switch draws the same
/// words again, so an equal last line needs a higher count.
pub fn new_outcome(
    before: &[UltracodeOutcome],
    now: &[UltracodeOutcome],
) -> Option<UltracodeOutcome> {
    let last = now.last()?;
    (now.len() > before.len() || !is_same(Some(last), before.last())).then(|| last.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: &str =
        "Ultracode on (this session only): dynamic workflows on every task. Effort stays xhigh.";
    const OFF: &str = "Ultracode off. Effort stays xhigh.";
    const NEEDS: &str = "Ultracode needs dynamic workflows enabled in /config.";
    const UNAVAILABLE: &str = "Ultracode isn’t available on Haiku 5.5.";

    fn refused(sentence: &str) -> Option<UltracodeOutcome> {
        Some(UltracodeOutcome::Refused {
            sentence: sentence.into(),
        })
    }

    #[test]
    fn reads_the_clis_exact_messages() {
        assert_eq!(parse_ultracode_outcome(ON), Some(UltracodeOutcome::On));
        assert_eq!(parse_ultracode_outcome(OFF), Some(UltracodeOutcome::Off));
    }

    #[test]
    fn reads_them_where_the_terminal_drew_them_wrapped() {
        let screen = [
            "❯ /effort ultracode on",
            "  ⎿  Ultracode on",
            "     (this session",
            "     only): dynamic workflows on every task.",
            "",
            "╭───╮",
        ]
        .join("\n");
        assert_eq!(parse_ultracode_outcome(&screen), Some(UltracodeOutcome::On));
        assert_eq!(
            parse_ultracode_outcome("  ⎿  Ultracode\n     off.\n"),
            Some(UltracodeOutcome::Off)
        );
    }

    #[test]
    fn reads_both_refusals_with_their_sentence_and_nothing_past_it() {
        assert_eq!(
            parse_ultracode_outcome(&format!("  ⎿  {NEEDS} Run it again.\n")),
            refused(NEEDS)
        );
        assert_eq!(
            parse_ultracode_outcome(&format!("  ⎿  {UNAVAILABLE}\n\n❯ ")),
            refused(UNAVAILABLE)
        );
        assert_eq!(
            parse_ultracode_outcome("Ultracode isn't available on Opus 4.8. Try another."),
            refused("Ultracode isn't available on Opus 4.8.")
        );
    }

    #[test]
    fn joins_a_refusal_the_terminal_wrapped() {
        assert_eq!(
            parse_ultracode_outcome("  ⎿  Ultracode needs dynamic\n     workflows enabled.\n"),
            refused("Ultracode needs dynamic workflows enabled.")
        );
    }

    #[test]
    fn stops_a_refusal_with_no_full_stop_where_the_clis_frame_begins() {
        assert_eq!(
            parse_ultracode_outcome("Ultracode isn’t available on this plan\n╭──╮"),
            refused("Ultracode isn’t available on this plan")
        );
    }

    #[test]
    fn keeps_a_sentence_that_never_ends_to_a_sane_length() {
        let outcome = parse_ultracode_outcome(&format!("Ultracode needs {}", "x".repeat(5000)));
        let Some(UltracodeOutcome::Refused { sentence }) = outcome else {
            panic!("not a refusal: {outcome:?}");
        };
        assert_eq!(sentence.encode_utf16().count(), 300);
    }

    #[test]
    fn takes_the_last_one() {
        assert_eq!(
            parse_ultracode_outcome(&format!("{ON}\n{OFF}")),
            Some(UltracodeOutcome::Off)
        );
        assert_eq!(
            parse_ultracode_outcome(&format!("{OFF}\n{ON}")),
            Some(UltracodeOutcome::On)
        );
        assert_eq!(
            parse_ultracode_outcome(&format!("{NEEDS}\n{ON}")),
            Some(UltracodeOutcome::On)
        );
        assert_eq!(
            parse_ultracode_outcome(&format!("{ON}\n{UNAVAILABLE}")),
            refused(UNAVAILABLE)
        );
    }

    #[test]
    fn does_not_take_the_command_itself_or_other_talk_of_it_for_an_outcome() {
        for screen in [
            "",
            "❯ /effort ultracode on",
            "❯ /effort ultracode off",
            "Ultracode on every task would be costly",
            "Ultracode off the table",
        ] {
            assert_eq!(parse_ultracode_outcome(screen), None, "{screen}");
        }
    }

    // switchUltracode's tests, as the screen before the switch and the screen it waits on.
    fn drawn(before: &str, now: &str) -> Option<UltracodeOutcome> {
        new_outcome(&find_outcomes(before), &find_outcomes(now))
    }

    #[test]
    fn does_not_count_an_earlier_line_still_on_screen_in_either_direction() {
        for line in [ON, OFF] {
            let screen = format!("{line}\n");
            assert_eq!(drawn(&screen, &screen), None, "{line}");
        }
    }

    #[test]
    fn counts_the_same_words_drawn_again() {
        assert_eq!(
            drawn(&format!("{ON}\n"), &format!("{ON}\n{ON}\n")),
            Some(UltracodeOutcome::On)
        );
    }

    #[test]
    fn counts_a_change_of_words_even_when_the_earlier_line_has_scrolled_away() {
        assert_eq!(
            drawn(&format!("{ON}\n"), &format!("{OFF}\n")),
            Some(UltracodeOutcome::Off)
        );
    }

    #[test]
    fn does_not_report_an_earlier_refusal_again_and_does_not_let_it_hide_a_success() {
        let needs = format!("{NEEDS}\n");
        assert_eq!(drawn(&needs, &needs), None);
        assert_eq!(
            drawn(&needs, &format!("{NEEDS}\n{ON}\n")),
            Some(UltracodeOutcome::On)
        );
    }

    #[test]
    fn says_the_clis_refusal_from_the_screen_also_when_drawn_again() {
        let once = format!("  ⎿  {NEEDS}\n");
        assert_eq!(drawn("", &once), refused(NEEDS));
        assert_eq!(
            drawn(&once, &format!("{once}  ⎿  {NEEDS}\n")),
            refused(NEEDS)
        );
    }

    #[test]
    fn sees_a_line_of_the_other_direction_and_then_the_answer() {
        assert_eq!(drawn("", OFF), Some(UltracodeOutcome::Off));
        assert_eq!(
            drawn("", &format!("{OFF}\n{ON}")),
            Some(UltracodeOutcome::On)
        );
    }
}
