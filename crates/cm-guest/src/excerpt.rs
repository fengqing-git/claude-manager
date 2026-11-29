//! Guest output quoted in errors and logs: one line, no control characters, bounded.

/// Characters kept from the end of the text; errors usually explain themselves last.
pub const MAX_EXCERPT_CHARS: usize = 600;

/// The end of `text` on one clean line: whitespace, control characters and
/// invisible direction or formatting marks collapse to single spaces, and at
/// most [`MAX_EXCERPT_CHARS`] characters remain (prefixed with `…` when cut).
pub fn excerpt(text: &str) -> String {
    let words: Vec<&str> = text
        .split(|character: char| {
            character.is_whitespace() || character.is_control() || is_invisible(character)
        })
        .filter(|word| !word.is_empty())
        .collect();
    let joined = words.join(" ");
    let count = joined.chars().count();
    if count <= MAX_EXCERPT_CHARS {
        joined
    } else {
        let tail: String = joined.chars().skip(count - MAX_EXCERPT_CHARS).collect();
        format!("…{tail}")
    }
}

/// Zero-width and bidirectional controls, which can make a log line read differently.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_end_on_one_clean_line() {
        assert_eq!(excerpt("E: one\n\x1b[31mE: two\r\n"), "E: one [31mE: two");
        assert_eq!(excerpt("evil\u{202e}txt.exe\u{200b}"), "evil txt.exe");
        let long = "x".repeat(10_000);
        let cut = excerpt(&long);
        assert_eq!(cut.chars().count(), MAX_EXCERPT_CHARS + 1);
        assert!(cut.starts_with('…'));
        assert_eq!(excerpt(""), "");
    }
}
