//! The desktop reads the same lines with JavaScript's regular expressions, so these read them as
//! JavaScript does: `.` stops at every line break, and `\d`, `\s` and `\S` know only JavaScript's
//! digits and white space, not Unicode's.

use regex::{Captures, Regex};

/// JavaScript's white space and line breaks, as `\s` and `String.prototype.trim` take them.
const SPACES: &str =
    r"\t\n\x0B\x0C\r \xA0\x{1680}\x{2000}-\x{200A}\x{2028}\x{2029}\x{202F}\x{205F}\x{3000}\x{FEFF}";
/// Any character but a line break, as JavaScript's `.` without the `s` flag.
const ANY: &str = r"[^\n\r\x{2028}\x{2029}]";

pub(crate) fn is_space(character: char) -> bool {
    let others = [
        '\u{2028}', '\u{2029}', '\u{202f}', '\u{205f}', '\u{3000}', '\u{feff}',
    ];
    matches!(character, '\t'..='\r' | ' ' | '\u{a0}' | '\u{1680}' | '\u{2000}'..='\u{200a}')
        || others.contains(&character)
}

/// `String.prototype.trim`.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// A pattern written as `newsLines.ts` writes it, compiled to match what it matches there.
pub(crate) fn pattern(source: &str) -> Regex {
    let mut out = String::with_capacity(source.len() * 2);
    let mut chars = source.chars();
    let mut is_class = false;
    while let Some(character) = chars.next() {
        match character {
            '\\' => match chars.next() {
                Some('d') if is_class => out.push_str("0-9"),
                Some('d') => out.push_str("[0-9]"),
                Some('s') if !is_class => out.push_str(&format!("[{SPACES}]")),
                Some('S') if !is_class => out.push_str(&format!("[^{SPACES}]")),
                Some(escaped) => {
                    out.push('\\');
                    out.push(escaped);
                }
                None => out.push('\\'),
            },
            '[' if !is_class => {
                is_class = true;
                out.push(character);
            }
            ']' if is_class => {
                is_class = false;
                out.push(character);
            }
            '.' if !is_class => out.push_str(ANY),
            _ => out.push(character),
        }
    }
    Regex::new(&out).expect("the news patterns are fixed and valid")
}

/// A group of a match, empty where it took nothing: `match[group] ?? ''`.
pub(crate) fn at<'a>(found: &Captures<'a>, group: usize) -> &'a str {
    found.get(group).map_or("", |matched| matched.as_str())
}

/// A pattern that takes exactly `text`.
pub(crate) fn exact(text: &str) -> String {
    format!("^{}$", regex::escape(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_as_javascript_reads() {
        let any = pattern("^a.c$");
        assert!(any.is_match("abc") && any.is_match("a\u{85}c"));
        assert!(!any.is_match("a\u{2028}c") && !any.is_match("a\rc"));
        let digits = pattern(r"^\d+[\da-f]$");
        assert!(digits.is_match("12f") && !digits.is_match("１２f"));
        let spaces = pattern(r"^\s*x\S$");
        assert!(spaces.is_match("\u{feff}\u{3000} xy") && !spaces.is_match("\u{85}xy"));
        assert!(!spaces.is_match("x\u{feff}"));
        assert!(pattern(r"^[^()]\.$").is_match("a.") && !pattern(r"^a\.$").is_match("ab"));
    }

    #[test]
    fn takes_the_same_white_space_in_patterns_and_trims() {
        let space = pattern(r"^\s$");
        let mut buffer = [0; 4];
        for character in (0..=0xFFFF).filter_map(char::from_u32) {
            let one: &str = character.encode_utf8(&mut buffer);
            assert_eq!(space.is_match(one), is_space(character), "{character:?}");
        }
    }

    #[test]
    fn trims_as_javascript_trims() {
        assert_eq!(trim("\u{feff} \n x y\u{3000}\t"), "x y");
        assert_eq!(trim("\u{85}x"), "\u{85}x");
    }

    #[test]
    fn takes_exactly_the_text() {
        let full = pattern(&exact("Nearly full (under 20 GB); a.b?"));
        assert!(full.is_match("Nearly full (under 20 GB); a.b?"));
        assert!(!full.is_match("Nearly full (under 20 GB); axb?") && !full.is_match("x"));
    }
}
