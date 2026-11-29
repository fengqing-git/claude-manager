//! JavaScript's text semantics where Rust's differ, so the ported parsers accept and reject the
//! same strings: JS `\s`/`trim()` (Unicode `White_Space` without U+0085, plus U+FEFF), JS `.`
//! without the `s` flag, and string indices counted in UTF-16 code units.

use regex::Regex;

/// JS `\s` as the body of a regex character class (`[{SPACE}]` is `\s`, `[^{SPACE}]` is `\S`).
const SPACE: &str = r"\t\n\x0B\x0C\r \x{A0}\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";

/// JS `.` without the `s` flag: anything but a line terminator.
const DOT: &str = r"[^\n\r\x{2028}\x{2029}]";

/// Compiles a pattern written with `{S}` for JS `\s` and `{D}` for JS `.`.
pub(crate) fn regex(pattern: &str) -> Regex {
    let expanded = pattern.replace("{S}", SPACE).replace("{D}", DOT);
    Regex::new(&expanded).expect("the ported patterns are constants, each covered by tests")
}

pub(crate) fn is_space(character: char) -> bool {
    matches!(
        character,
        '\t'..='\r'
            | ' '
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn is_line_terminator(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// `String.prototype.trim`.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `String.prototype.trimStart`.
pub(crate) fn trim_start(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `text.replace(/\s+/g, ' ')`.
pub(crate) fn collapse_spaces(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    let mut is_in_space = false;
    for character in text.chars() {
        if is_space(character) {
            if !is_in_space {
                collapsed.push(' ');
            }
            is_in_space = true;
        } else {
            collapsed.push(character);
            is_in_space = false;
        }
    }
    collapsed
}

/// The longest prefix of `text` that is at most `units` UTF-16 code units long. Where JS's
/// `slice` would cut a surrogate pair in half and keep the high half, this keeps neither: a Rust
/// string cannot hold a lone surrogate.
pub(crate) fn utf16_prefix(text: &str, units: usize) -> &str {
    let mut used = 0;
    for (index, character) in text.char_indices() {
        used += character.len_utf16();
        if used > units {
            return &text[..index];
        }
    }
    text
}

/// `^.*?[.!?](?=\s|$)`: the text up to its first `.`, `!` or `?` that ends the text or comes
/// before a space. `is_dot_all` is the `s` flag; without it the search stops at a line
/// terminator, as JS's `.` does.
pub(crate) fn first_sentence_end(text: &str, is_dot_all: bool) -> Option<&str> {
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        if matches!(character, '.' | '!' | '?') {
            let is_end = characters.peek().is_none_or(|&(_, next)| is_space(next));
            if is_end {
                return Some(&text[..index + character.len_utf8()]);
            }
        }
        if !is_dot_all && is_line_terminator(character) {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_what_javascript_trims() {
        assert_eq!(trim("\u{FEFF}\u{3000} a \u{A0}\t"), "a");
        assert_eq!(trim_start("\u{FEFF} a "), "a ");
        // U+0085 is Unicode white space but not JavaScript's.
        assert_eq!(trim("\u{85}a\u{85}"), "\u{85}a\u{85}");
    }

    #[test]
    fn spells_javascript_space_and_dot_in_patterns() {
        let pattern = regex(r"^[{S}]+{D}$");
        assert!(pattern.is_match("\u{FEFF}\u{3000}x"));
        assert!(!pattern.is_match("\u{85}x"));
        assert!(!pattern.is_match(" \u{2028}"));
    }

    #[test]
    fn collapses_runs_of_spaces_into_one() {
        assert_eq!(collapse_spaces("a \n\t b\u{3000}c "), "a b c ");
    }

    #[test]
    fn cuts_in_utf16_units_without_splitting_a_pair() {
        assert_eq!(utf16_prefix("ab😀c", 3), "ab");
        assert_eq!(utf16_prefix("ab😀c", 4), "ab😀");
        assert_eq!(utf16_prefix("中文", 300), "中文");
    }

    #[test]
    fn ends_a_sentence_only_before_a_space_or_the_end() {
        assert_eq!(
            first_sentence_end("Opus 4.8. Try", false),
            Some("Opus 4.8.")
        );
        assert_eq!(first_sentence_end("no stop", false), None);
        assert_eq!(first_sentence_end("line\nend.", false), None);
        assert_eq!(first_sentence_end("line\nend.", true), Some("line\nend."));
    }
}
