//! Words of Claude, members and plugins made fit for a card: plain, cut to what a card takes,
//! and measured against what one shows.

use cm_model::plain_text::{hides_characters, plain_line, plain_paragraphs, plain_verbatim};
use cm_proto::{MAX_DESK_NOTICE_CHARS, MAX_DESK_NOTICE_WHAT_CHARS, MAX_DESK_NOTICE_WHO_CHARS};

/// Half-width characters on a line of a card's command, at the least.
const COLUMNS: usize = 40;
/// Lines of a command a card shows without scrolling.
const ROWS: usize = 10;
const TAB: usize = 8;

/// A text as a card has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fitted {
    pub(super) text: String,
    /// It is only the start.
    pub(super) is_cut: bool,
}

/// What reads by its spaces (a command, a plan), as it is.
pub(super) fn verbatim(text: &str) -> Fitted {
    let plain = plain_verbatim(text);
    match plain.char_indices().nth(MAX_DESK_NOTICE_CHARS) {
        Some((end, _)) => Fitted {
            text: plain[..end].to_owned(),
            is_cut: true,
        },
        None => Fitted {
            text: plain,
            is_cut: false,
        },
    }
}

/// Whether [`verbatim`] shows `text` as it is: nothing hides in it, and nothing was taken out,
/// such as marks piled up on one letter.
pub(super) fn is_as_shown(text: &str) -> bool {
    !hides_characters(text) && plain_verbatim(text) == text
}

/// Prose, in its paragraphs.
pub(super) fn prose(text: &str) -> String {
    plain_paragraphs(text, MAX_DESK_NOTICE_CHARS)
}

/// Whether a card holds only the start of that prose.
pub(super) fn is_cut(text: &str) -> bool {
    plain_paragraphs(text, usize::MAX).chars().count() > MAX_DESK_NOTICE_CHARS
}

/// [`prose`], none when nothing of it shows.
pub(super) fn prose_of(text: Option<&str>) -> Option<String> {
    text.map(prose).filter(|text| !text.is_empty())
}

/// A name or a title.
pub(super) fn title(text: &str) -> String {
    plain_line(text, MAX_DESK_NOTICE_CHARS)
}

pub(super) fn title_of(text: Option<&str>) -> Option<String> {
    text.map(title).filter(|text| !text.is_empty())
}

pub(super) fn who(name: &str) -> String {
    plain_line(name, MAX_DESK_NOTICE_WHO_CHARS)
}

/// [`who`] of a usage limit, whose name says in brackets which sign-in, `Work (Claude Desktop)`:
/// that comes on top, for only the name before it is cut.
pub(super) fn whose_limit(name: &str) -> String {
    let name = plain_line(name, usize::MAX);
    match name.rsplit_once(" (") {
        Some((own, which)) if which.ends_with(')') => format!("{} ({which}", who(own)),
        _ => who(&name),
    }
}

pub(super) fn what(words: &str) -> String {
    plain_line(words, MAX_DESK_NOTICE_WHAT_CHARS)
}

/// Whether a card shows all of `text` at once, its lines broken between words.
pub(super) fn fits(text: &str) -> bool {
    let mut rows = 0;
    for line in text.split('\n') {
        rows += rows_of(line);
        if rows > ROWS {
            return false;
        }
    }
    true
}

fn rows_of(line: &str) -> usize {
    let (mut rows, mut column) = (1, 0);
    for word in line.split_inclusive([' ', '\t']) {
        let shown = word.trim_end_matches([' ', '\t']);
        let width = width_of(shown);
        if column > 0 && column + width > COLUMNS {
            rows += 1;
            column = 0;
        }
        column += width;
        if column > COLUMNS {
            rows += (column - 1) / COLUMNS;
            column = (column - 1) % COLUMNS + 1;
        }
        column += width_of(&word[shown.len()..]);
    }
    rows
}

/// At the most: whatever is not ASCII counts as wide.
fn width_of(text: &str) -> usize {
    text.chars()
        .map(|character| match character {
            '\t' => TAB,
            character if character.is_ascii() => 1,
            _ => 2,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_keeps_its_spaces_and_says_when_it_was_cut() {
        assert_eq!(
            verbatim("a  b\r\n\tc\u{202e}"),
            Fitted {
                text: "a  b\n\tc".to_owned(),
                is_cut: false,
            }
        );
        let long = "指".repeat(MAX_DESK_NOTICE_CHARS + 1);
        let cut = verbatim(&long);
        assert!(cut.is_cut);
        assert_eq!(cut.text.chars().count(), MAX_DESK_NOTICE_CHARS);
        assert!(!verbatim(&long[3..]).is_cut);
    }

    #[test]
    fn ten_lines_fit_a_card_and_no_more() {
        assert!(fits(&["ls"; ROWS].join("\n")));
        assert!(!fits(&["ls"; ROWS + 1].join("\n")));
        assert!(fits(&"x".repeat(COLUMNS * ROWS)));
        assert!(!fits(&"x".repeat(COLUMNS * ROWS + 1)));
        assert!(fits(&"指".repeat(COLUMNS / 2 * ROWS)));
        assert!(!fits(&"指".repeat(COLUMNS / 2 * ROWS + 1)));
        assert!(!fits(&"\n".repeat(ROWS)), "empty lines take room too");
    }

    #[test]
    fn lines_break_between_words() {
        let word = "x".repeat(25);
        assert_eq!(rows_of(&[word.as_str(); 3].join(" ")), 3);
        assert_eq!(rows_of("git status --short"), 1);
        assert_eq!(rows_of(""), 1);
        assert_eq!(
            rows_of(&format!("a {}", "x".repeat(COLUMNS * 2))),
            3,
            "a word longer than a line starts on its own"
        );
        assert!(!fits(&[word.as_str(); ROWS + 1].join(" ")));
    }

    #[test]
    fn one_line_is_short() {
        assert_eq!(who(" 實驗室\n"), "實驗室");
        assert_eq!(who(&"長".repeat(40)).chars().count(), 24);
        assert_eq!(what(&"長".repeat(90)).chars().count(), 60);
        assert_eq!(prose_of(Some(" \u{200f}\n")), None);
    }
}
