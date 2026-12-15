//! Text a plugin wrote, on its way to an account's Claude: characters that hide words, change
//! their order on screen or break lines where nobody sees a break never pass.

/// Invisible or reordering characters: bidirectional controls, zero-width spaces and joiners
/// that join nothing, fillers, and the tag and variation-selector blocks that can spell out
/// words no one sees. Joiners inside emoji and scripts (U+200C, U+200D) and the emoji
/// variation selectors (U+FE00–U+FE0F) stay.
pub(crate) fn is_hidden(character: char) -> bool {
    matches!(
        character,
        '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180E}'
            | '\u{200B}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
            | '\u{E0100}'..='\u{E01EF}'
    )
}

/// Control characters but the tab and the line breaks Markdown uses.
pub(crate) fn is_stray_control(character: char) -> bool {
    character.is_control() && !matches!(character, '\t' | '\n' | '\r')
}

/// `text` without hidden and stray control characters (a carriage return too), cut to at most
/// `max_chars` characters with `…` at the end when it was longer.
pub(crate) fn clean(text: &str, max_chars: usize) -> String {
    let mut cleaned = String::with_capacity(text.len().min(max_chars * 4));
    let mut kept = 0;
    for character in text.chars() {
        if is_hidden(character) || is_stray_control(character) || character == '\r' {
            continue;
        }
        if kept == max_chars {
            cleaned.pop();
            cleaned.push('…');
            return cleaned;
        }
        cleaned.push(character);
        kept += 1;
    }
    cleaned
}

/// `text` as one line: [`clean`], with every run of whitespace a single space.
pub(crate) fn one_line(text: &str, max_chars: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    clean(&words.join(" "), max_chars)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn hides_tags_bidirectional_controls_and_zero_width_spaces() {
        for character in [
            '\u{E0041}',
            '\u{202E}',
            '\u{2066}',
            '\u{200B}',
            '\u{FEFF}',
            '\u{2028}',
        ] {
            assert!(is_hidden(character), "{:X}", u32::from(character));
        }
        for character in ['a', 'é', '中', '\u{200D}', '\u{FE0F}', '😀'] {
            assert!(!is_hidden(character), "{:X}", u32::from(character));
        }
    }

    #[test]
    fn cleaning_drops_what_hides_and_cuts_long_text() {
        assert_eq!(
            clean("ok\u{E0049}\u{E0047}\u{202E} line\r\nnext\u{7}", 100),
            "ok line\nnext"
        );
        assert_eq!(clean("abcdef", 4), "abc…");
        assert_eq!(clean("abcd", 4), "abcd");
        assert_eq!(one_line("  a\n\n b\tc ", 10), "a b c");
    }
}
