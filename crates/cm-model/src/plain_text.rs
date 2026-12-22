//! Text someone else wrote, such as a plugin's notification, made fit to show as plain text:
//! without control characters or characters that change the writing direction, without marks
//! stacked into a tower on one character, and no longer than it may be.

use std::sync::LazyLock;

use regex::Regex;

/// Marks kept on one character: enough for the accents of any script, too few to cover the
/// lines around it.
pub const MAX_STACKED_MARKS: usize = 4;

/// What a cut text ends with.
const ELLIPSIS: char = '…';

/// Marks with nothing to sit on at the start of a line, and those past the first few on one
/// character.
static STACKED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"^\p{{M}}+|(\p{{M}}{{{MAX_STACKED_MARKS}}})\p{{M}}+"
    ))
    .expect("the pattern of stacked marks is valid")
});

/// Nothing but white space and characters that only act on others or show as a gap.
static BLANK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[\s\p{Default_Ignorable_Code_Point}\u{2800}]*$")
        .expect("the pattern of blank text is valid")
});

/// What a reader would not see, or would take for a plain space: every other space, control,
/// format, private and unassigned characters, and blank letters.
static HIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[[\s\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Default_Ignorable_Code_Point}\u{2800}]--[\n\t ]]")
        .expect("the pattern of hidden characters is valid")
});

/// An emoji with its own presentation selector, which hides nothing.
static SELECTED_EMOJI: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\p{Extended_Pictographic}\u{fe0f}")
        .expect("the pattern of an emoji and its selector is valid")
});

/// `Bidi_Control`: characters that turn the text around them.
fn changes_direction(character: char) -> bool {
    matches!(
        character,
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

fn is_line_break(character: char) -> bool {
    matches!(
        character,
        '\n' | '\r' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn is_shown(character: char) -> bool {
    character == '\t'
        || !(character.is_control() || changes_direction(character) || character == '\u{feff}')
}

/// The text's lines, each without what must not show, its white space collapsed and its marks
/// cut down.
fn clean_lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n")
        .split(is_line_break)
        .map(|line| {
            let shown: String = line
                .chars()
                .filter(|&character| is_shown(character))
                .collect();
            let spaced = shown.split_whitespace().collect::<Vec<_>>().join(" ");
            STACKED.replace_all(&spaced, "$1").into_owned()
        })
        .collect()
}

/// `text` cut to `max_chars` characters, the last of them `…` when anything was cut.
fn cut(text: String, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text;
    }
    let mut kept: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    kept.truncate(kept.trim_end().len());
    if max_chars > 0 {
        kept.push(ELLIPSIS);
    }
    kept
}

/// Whether a reader sees nothing of `text`, such as a name of zero-width characters alone.
pub fn is_blank(text: &str) -> bool {
    BLANK.is_match(text)
}

/// Whether `text` holds more than a reader sees of it, so that a command, say, is not judged by
/// how it looks. The app names the same characters (`features/crew/task/commandText.ts`).
pub fn hides_characters(text: &str) -> bool {
    HIDDEN.is_match(&SELECTED_EMOJI.replace_all(text, ""))
}

/// The text with its lines and white space as they are, without what must not show: for what
/// reads by its spaces, such as a command or a plan.
pub fn plain_verbatim(text: &str) -> String {
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .split(is_line_break)
        .map(|line| {
            let shown: String = line
                .chars()
                .filter(|&character| is_shown(character))
                .collect();
            STACKED.replace_all(&shown, "$1").into_owned()
        })
        .collect();
    lines.join("\n")
}

/// One line: line breaks become spaces, and each run of white space a single space.
pub fn plain_line(text: &str, max_chars: usize) -> String {
    let line = clean_lines(text)
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    cut(line, max_chars)
}

/// Quotation marks, and what looks like them.
fn is_quotation_mark(character: char) -> bool {
    matches!(
        character,
        '"' | '\u{ab}'
            | '\u{bb}'
            | '\u{201c}'..='\u{201f}'
            | '\u{2033}'
            | '\u{2036}'
            | '\u{275d}'
            | '\u{275e}'
            | '\u{300c}'..='\u{300f}'
            | '\u{301d}'..='\u{301f}'
            | '\u{ff02}'
            | '\u{ff62}'
            | '\u{ff63}'
    )
}

/// One line to stand between quotation marks, as a name within a sentence: without any of its
/// own, which would seem to end them and let the rest pass for words of the app.
pub fn quotable_line(text: &str, max_chars: usize) -> String {
    let unquoted: String = text
        .chars()
        .filter(|&character| !is_quotation_mark(character))
        .collect();
    plain_line(&unquoted, max_chars)
}

/// Lines kept as they are, at most one empty line in a row, none at the start or the end.
pub fn plain_paragraphs(text: &str, max_chars: usize) -> String {
    let mut lines: Vec<String> = Vec::new();
    for line in clean_lines(text) {
        let is_extra_blank = line.is_empty() && lines.last().is_none_or(String::is_empty);
        if !is_extra_blank {
            lines.push(line);
        }
    }
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    cut(lines.join("\n"), max_chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_control_characters_and_what_turns_text_around() {
        assert_eq!(
            plain_line("Rain\u{7} at \u{1b}[31m5\u{202e}pm", 100),
            "Rain at [31m5pm"
        );
        assert_eq!(
            plain_line("\u{2067}evil\u{2069}\u{200f}.exe\u{feff}", 100),
            "evil.exe"
        );
        assert_eq!(plain_line("  \t\u{3000} \u{7}", 100), "");
    }

    #[test]
    fn a_line_joins_its_lines_and_paragraphs_keep_them() {
        let text = " First\r\nsecond\u{2028}\n\n\n\tthird  part \n\n";
        assert_eq!(plain_line(text, 100), "First second third part");
        assert_eq!(plain_paragraphs(text, 100), "First\nsecond\n\nthird part");
        assert_eq!(plain_paragraphs("\n\nalone\u{85}", 100), "alone");
    }

    #[test]
    fn what_a_reader_would_not_see_is_noticed() {
        for plain in [
            "cargo test --locked\n\t--offline",
            "echo '你好，世界' | tee /tmp/out",
            "say ❤\u{fe0f} twice",
        ] {
            assert!(!hides_characters(plain), "{plain:?}");
        }
        for hiding in [
            "rm -rf /tmp/a\u{a0}b",
            "echo safe\u{202e}elif",
            "curl example.com\u{200b}.evil.example",
            "ls\u{3164}",
            "ls \u{2800}",
            "a\u{fe0f}",
            "printf '\u{1b}[2K'",
            "line\rover",
            "\u{e000}",
        ] {
            assert!(hides_characters(hiding), "{hiding:?}");
        }
    }

    #[test]
    fn verbatim_text_keeps_its_spaces() {
        assert_eq!(
            plain_verbatim("if x:\r\n    print('a  b')\u{7}\n\n\u{202e}done\u{2028}end"),
            "if x:\n    print('a  b')\n\ndone\nend"
        );
        assert_eq!(plain_verbatim("  \tcode  "), "  \tcode  ");
    }

    #[test]
    fn a_name_ends_no_quotation_it_stands_in() {
        assert_eq!(
            quotable_line("客服」看記錄，不讓「任何人", 100),
            "客服看記錄，不讓任何人"
        );
        assert_eq!(
            quotable_line("a”b“c\"d『e』f「g」h«i»j″k‶l❝m❞n〝o〞p＂q｢r｣", 100),
            "abcdefghijklmnopqr"
        );
        assert_eq!(quotable_line("O’Brien", 100), "O’Brien");
        assert_eq!(quotable_line(" “Mia”\n「Chen」 ", 100), "Mia Chen");
        assert_eq!(quotable_line("「額度」快用完了", 4), "額度快…");
        assert_eq!(quotable_line("「」", 100), "");
    }

    #[test]
    fn keeps_accents_and_cuts_towers_of_marks() {
        let vietnamese = "Vie\u{323}\u{302}t";
        assert_eq!(plain_line(vietnamese, 100), vietnamese);
        let hebrew = "\u{5e9}\u{5bc}\u{5b4}\u{5c1}";
        assert_eq!(plain_line(hebrew, 100), hebrew);
        let tower = format!("Z{}a", "\u{301}\u{316}\u{334}".repeat(20));
        assert_eq!(
            plain_line(&tower, 100),
            "Z\u{301}\u{316}\u{334}\u{301}a",
            "four marks stay on the letter"
        );
        let hidden = format!("Z{}a", "\u{301}\u{7}".repeat(8));
        assert_eq!(plain_line(&hidden, 100), "Z\u{301}\u{301}\u{301}\u{301}a");
        assert_eq!(
            plain_paragraphs("\u{301}\u{302}top\n \u{303}next", 100),
            "top\nnext"
        );
    }

    #[test]
    fn keeps_emoji_sequences_whole() {
        for emoji in ["👩🏽‍💻", "👨‍👩‍👧‍👦", "❤️‍🔥", "1️⃣", "🏴󠁧󠁢󠁳󠁣󠁴󠁿"]
        {
            assert_eq!(plain_line(emoji, 100), emoji);
        }
    }

    #[test]
    fn text_that_shows_nothing_is_blank() {
        for blank in [
            "",
            " \t",
            "\u{200b}",
            "\u{200d}\u{2060} \u{ad}",
            "\u{3164}",
            "\u{2800}",
        ] {
            assert!(is_blank(blank), "{blank:?}");
        }
        for shown in ["A", "\u{200b}陳", "🙂", "❤️", "—"] {
            assert!(!is_blank(shown), "{shown:?}");
        }
    }

    #[test]
    fn cuts_by_characters_and_says_so() {
        assert_eq!(plain_line("額度快用完了", 6), "額度快用完了");
        assert_eq!(plain_line("額度快用完了", 4), "額度快…");
        assert_eq!(plain_line("one two three", 5), "one…");
        assert_eq!(
            plain_paragraphs(&"字".repeat(1200), 1000).chars().count(),
            1000
        );
    }
}
