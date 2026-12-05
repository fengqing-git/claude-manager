//! The name an attached file takes in Linux: one that stays itself after `@` in a message and in
//! a shell, and can't leave its folder.

/// The longest name kept, in characters; and in bytes, well under Linux's 255 for one name.
const MAX_CHARS: usize = 100;
const MAX_BYTES: usize = 200;
/// An extension longer than this, its dot counted, is cut like the rest of the name.
const MAX_EXTENSION_CHARS: usize = 20;

/// `name` with letters, digits, `.`, `-` and `_` kept and everything else `_`; without a leading
/// `.`; cut to about [`MAX_CHARS`] with its extension kept; `file` when nothing is left.
///
/// It always ends in an ASCII letter, digit or `_`, one `_` added if need be: Claude Code reads
/// an `@path` only up to the last of those, so `@…/報告` would name the folder.
pub(super) fn safe_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .map(|character| if is_kept(character) { character } else { '_' })
        .collect();
    let kept = kept.trim_start_matches('.').trim_end_matches('.');
    if kept.is_empty() {
        return "file".to_owned();
    }
    let mut safe = shortened(kept);
    if !safe.ends_with(|last: char| last.is_ascii_alphanumeric() || last == '_') {
        safe.push('_');
    }
    safe
}

fn is_kept(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '.' | '-' | '_') || is_accent(character)
}

/// Accents and voicing marks written apart from their letter, as file names from a Mac may have
/// them (`é`, `が`); `is_alphanumeric` does not count them.
fn is_accent(character: char) -> bool {
    matches!(
        character,
        '\u{300}'..='\u{36f}'
            | '\u{1ab0}'..='\u{1aff}'
            | '\u{1dc0}'..='\u{1dff}'
            | '\u{20d0}'..='\u{20ff}'
            | '\u{3099}'..='\u{309a}'
            | '\u{fe20}'..='\u{fe2f}'
    )
}

/// `name` cut to the limits, in front of its extension.
fn shortened(name: &str) -> String {
    if name.chars().count() <= MAX_CHARS && name.len() <= MAX_BYTES {
        return name.to_owned();
    }
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if name[dot..].chars().count() <= MAX_EXTENSION_CHARS => name.split_at(dot),
        _ => (name, ""),
    };
    let chars = MAX_CHARS - extension.chars().count();
    let bytes = MAX_BYTES - extension.len();
    let end = stem
        .char_indices()
        .take(chars)
        .map(|(at, character)| at + character.len_utf8())
        .take_while(|end| *end <= bytes)
        .last()
        .unwrap_or(0);
    format!("{}{extension}", &stem[..end])
}
