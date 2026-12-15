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

/// One line: line breaks become spaces, and each run of white space a single space.
pub fn plain_line(text: &str, max_chars: usize) -> String {
    let line = clean_lines(text)
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    cut(line, max_chars)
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
