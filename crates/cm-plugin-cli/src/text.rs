//! Which characters the texts of a plugin may hold. A name, a summary or a title is one line of
//! text people see; a description is Markdown, which may also break lines and indent. Characters
//! that hide or reorder text are refused rather than dropped: the developer fixes the file.

/// Characters that can disguise text: zero-width characters, bidirectional controls, invisible
/// separators and the byte order mark.
pub fn is_disguising(character: char) -> bool {
    matches!(
        character,
        '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'
    )
}

/// Joins emoji and the letters of some scripts: the only invisible characters a description
/// keeps.
pub fn is_joiner(character: char) -> bool {
    matches!(character, '\u{200C}' | '\u{200D}')
}

/// Invisible characters [`is_disguising`] does not name: soft hyphens, fillers, blanks and the
/// tag characters that can spell out hidden text.
pub fn is_blank(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{180E}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{FFA0}'
            | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E007F}'
    )
}

/// Whether one line of display text (a name, summary, reason or title) may hold the character.
pub fn is_line_character(character: char) -> bool {
    !(character.is_control() || is_disguising(character))
}

/// Whether a description may hold the character: line breaks and tabs, joiners, and nothing
/// else that is a control, disguising or blank.
pub fn is_description_character(character: char) -> bool {
    matches!(character, '\n' | '\r' | '\t')
        || is_joiner(character)
        || !(character.is_control() || is_disguising(character) || is_blank(character))
}

/// Where a character is in a text: lines and columns count from 1, columns in characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
    pub character: char,
}

/// The first character of `text` that `allowed` refuses.
pub fn first_refused(text: &str, allowed: impl Fn(char) -> bool) -> Option<Position> {
    let mut line = 1;
    let mut column = 0;
    for character in text.chars() {
        column += 1;
        if !allowed(character) {
            return Some(Position {
                line,
                column,
                character,
            });
        }
        if character == '\n' {
            line += 1;
            column = 0;
        }
    }
    None
}

/// What kind of character a refused one is, for messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    LineBreak,
    Control,
    ZeroWidth,
    Bidirectional,
    ByteOrderMark,
    Invisible,
    Tag,
}

pub fn kind(character: char) -> Kind {
    match character {
        '\n' | '\r' | '\u{2028}' | '\u{2029}' => Kind::LineBreak,
        '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => {
            Kind::Bidirectional
        }
        '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{2065}' => Kind::ZeroWidth,
        '\u{FEFF}' => Kind::ByteOrderMark,
        '\u{E0000}'..='\u{E007F}' => Kind::Tag,
        character if character.is_control() => Kind::Control,
        _ => Kind::Invisible,
    }
}

/// The kind's name in reports.
pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::LineBreak => "line_break",
        Kind::Control => "control",
        Kind::ZeroWidth => "zero_width",
        Kind::Bidirectional => "bidirectional",
        Kind::ByteOrderMark => "byte_order_mark",
        Kind::Invisible => "invisible",
        Kind::Tag => "tag",
    }
}

/// `U+202E` for messages.
pub fn code_point(character: char) -> String {
    format!("U+{:04X}", u32::from(character))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_refuses_breaks_and_disguises() {
        for refused in [
            '\n', '\t', '\u{7}', '\u{200B}', '\u{202E}', '\u{2066}', '\u{FEFF}',
        ] {
            assert!(!is_line_character(refused), "{refused:?}");
        }
        for kept in ['a', '字', ' ', '\u{00AD}', '\u{3000}'] {
            assert!(is_line_character(kept), "{kept:?}");
        }
    }

    #[test]
    fn descriptions_keep_breaks_tabs_and_joiners() {
        for kept in [
            '\n', '\r', '\t', '\u{200C}', '\u{200D}', '字', '😀', '\u{FE0F}',
        ] {
            assert!(is_description_character(kept), "{kept:?}");
        }
        for refused in [
            '\u{7}',
            '\u{200B}',
            '\u{202E}',
            '\u{2060}',
            '\u{FEFF}',
            '\u{00AD}',
            '\u{3164}',
            '\u{E0041}',
        ] {
            assert!(!is_description_character(refused), "{refused:?}");
        }
    }

    #[test]
    fn positions_count_lines_and_characters() {
        let text = "第一行\n第二\u{202E}行";
        assert_eq!(
            first_refused(text, is_description_character),
            Some(Position {
                line: 2,
                column: 3,
                character: '\u{202E}'
            })
        );
        assert_eq!(first_refused("fine\n", is_description_character), None);
        assert_eq!(kind('\u{202E}'), Kind::Bidirectional);
        assert_eq!(kind('\u{200B}'), Kind::ZeroWidth);
        assert_eq!(kind('\u{E0041}'), Kind::Tag);
        assert_eq!(code_point('\u{202E}'), "U+202E");
    }
}
