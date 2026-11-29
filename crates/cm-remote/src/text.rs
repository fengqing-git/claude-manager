//! What text each kind of field may hold, and fitting arbitrary text into a field a person reads.

use crate::error::FormatError;

const ELLIPSIS: char = '…';

#[derive(Clone, Copy)]
pub(crate) enum Text {
    /// Shown to a person deciding whom to trust: nothing that could disguise it (see
    /// [`is_disguising`]), not empty, and no surrounding white space.
    Name,
    /// Shown to a person, such as a notification's title or body: nothing that could disguise
    /// it. It may be empty.
    Shown,
    /// What the relay server takes as an identifier: `[A-Za-z0-9._-]`, not empty.
    Identifier,
    /// Printable ASCII without spaces, such as a version or a method name.
    Token,
    /// Any UTF-8.
    Free,
}

pub(crate) fn check_text(
    text: &str,
    kind: Text,
    limit: usize,
    what: &'static str,
) -> Result<(), FormatError> {
    if text.len() > limit {
        return Err(FormatError::TooLong {
            what,
            limit,
            actual: text.len(),
        });
    }
    let is_allowed = match kind {
        Text::Name => !text.is_empty() && text.trim() == text && is_shown_safely(text),
        Text::Shown => is_shown_safely(text),
        Text::Identifier => !text.is_empty() && text.bytes().all(is_identifier_byte),
        Text::Token => !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_graphic()),
        Text::Free => true,
    };
    if is_allowed {
        Ok(())
    } else {
        Err(FormatError::Text(what))
    }
}

/// `text` made fit for a name, a notification's title or its body, at most `limit` bytes.
///
/// Characters that could disguise it are dropped, line breaks and tabs among them becoming one
/// space; the white space around it is trimmed; if it is still too long it is cut at a
/// character boundary and ends with an ellipsis. What comes out is empty when nothing visible
/// was left, which a name may not be: fall back to a default then.
pub fn fit_text(text: &str, limit: usize) -> String {
    let cleaned = clean(text);
    let cleaned = cleaned.trim();
    if cleaned.len() <= limit {
        return cleaned.to_owned();
    }
    let Some(room) = limit.checked_sub(ELLIPSIS.len_utf8()) else {
        return cleaned[..cleaned.floor_char_boundary(limit)]
            .trim_end()
            .to_owned();
    };
    let mut fitted = cleaned[..cleaned.floor_char_boundary(room)]
        .trim_end()
        .to_owned();
    fitted.push(ELLIPSIS);
    fitted
}

/// `text` cleaned as [`fit_text`] cleans it, then cut to at most `limit` bytes on a character
/// boundary without any mark, and whether it was cut: whoever shows it adds a mark of its own.
pub(crate) fn cut_text(text: &str, limit: usize) -> (String, bool) {
    let cleaned = clean(text);
    let cleaned = cleaned.trim();
    if cleaned.len() <= limit {
        return (cleaned.to_owned(), false);
    }
    let cut = cleaned[..cleaned.floor_char_boundary(limit)].trim_end();
    (cut.to_owned(), true)
}

/// Drops what could disguise `text`, each run of disguising white space becoming one space.
fn clean(text: &str) -> String {
    let mut cleaned = String::with_capacity(text.len());
    for character in text.chars() {
        if !is_disguising(character) {
            cleaned.push(character);
        } else if character.is_whitespace() && !cleaned.ends_with(char::is_whitespace) {
            cleaned.push(' ');
        }
    }
    cleaned
}

fn is_shown_safely(text: &str) -> bool {
    !text.chars().any(is_disguising)
}

/// Control characters, line and paragraph separators, and the format characters (Unicode's
/// `Cf`), all of which could break a line, reorder what a person reads or hide part of it. The
/// two joiners stay: emoji sequences and several scripts need them, and they only join.
fn is_disguising(character: char) -> bool {
    character.is_control()
        || matches!(
            character,
            '\u{00AD}'
                | '\u{0600}'..='\u{0605}'
                | '\u{061C}'
                | '\u{06DD}'
                | '\u{070F}'
                | '\u{0890}'..='\u{0891}'
                | '\u{08E2}'
                | '\u{180E}'
                | '\u{200B}'
                | '\u{200E}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{FEFF}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{110BD}'
                | '\u{110CD}'
                | '\u{13430}'..='\u{1343F}'
                | '\u{1BCA0}'..='\u{1BCA3}'
                | '\u{1D173}'..='\u{1D17A}'
                | '\u{E0001}'
                | '\u{E0020}'..='\u{E007F}'
        )
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

#[cfg(test)]
#[path = "text_tests.rs"]
mod tests;
