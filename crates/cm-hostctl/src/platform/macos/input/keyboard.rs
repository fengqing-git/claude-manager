//! Typing text and pressing key combinations.

use super::super::super::{Key, KeyCombo, PlatformError};
use super::events::{self, HeldModifiers, MAX_TEXT_UNITS, Poster};
use super::keycodes;

/// Most presses of one combination per call.
const MAX_REPEAT: u32 = 1000;

/// One step of typing a text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Typing {
    /// UTF-16 units sent as one key event's string.
    Text(Vec<u16>),
    /// A key pressed instead of inserted, for line breaks and tabs.
    Key(u16),
}

pub(super) fn press(poster: &Poster, combo: &KeyCombo, repeat: u32) -> Result<(), PlatformError> {
    let key = keycodes::key_code(&combo.key).ok_or_else(|| match combo.key {
        Key::Character(character) => {
            PlatformError::NotFound(format!("a key for `{character}` on a US keyboard"))
        }
        _ => PlatformError::Unsupported("function keys above F20"),
    })?;
    let mut modifiers = combo.modifiers;
    modifiers.shift |= key.needs_shift;
    let flags = events::modifier_flags(modifiers) | events::key_flags(key.kind);
    let held = HeldModifiers::press(poster, modifiers)?;
    for _ in 0..repeat.clamp(1, MAX_REPEAT) {
        poster.key(key.code, true, flags)?;
        events::pause(5);
        poster.key(key.code, false, flags)?;
        events::pause(10);
    }
    held.release()
}

pub(super) fn type_text(poster: &Poster, text: &str) -> Result<(), PlatformError> {
    for step in typing_plan(text) {
        match step {
            Typing::Text(units) => poster.text(&units)?,
            Typing::Key(code) => {
                poster.key(code, true, events::key_flags(keycodes::KeyKind::Plain))?;
                poster.key(code, false, events::key_flags(keycodes::KeyKind::Plain))?;
            }
        }
        // Some apps (Electron, terminals) drop keys that arrive faster than this.
        events::pause(3);
    }
    Ok(())
}

/// Splits text into key events: runs of at most [`MAX_TEXT_UNITS`] UTF-16 units that never
/// split a surrogate pair, with line breaks as Return and tabs as Tab. Other control
/// characters are dropped; they have no meaning when typed.
fn typing_plan(text: &str) -> Vec<Typing> {
    let mut plan = Vec::new();
    let mut run: Vec<u16> = Vec::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let key = match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                Some(keycodes::RETURN)
            }
            '\n' => Some(keycodes::RETURN),
            '\t' => Some(keycodes::TAB),
            _ => None,
        };
        if let Some(code) = key {
            if !run.is_empty() {
                plan.push(Typing::Text(std::mem::take(&mut run)));
            }
            plan.push(Typing::Key(code));
            continue;
        }
        if character.is_control() {
            continue;
        }
        let mut buffer = [0_u16; 2];
        let units = character.encode_utf16(&mut buffer);
        if run.len() + units.len() > MAX_TEXT_UNITS {
            plan.push(Typing::Text(std::mem::take(&mut run)));
        }
        run.extend_from_slice(units);
    }
    if !run.is_empty() {
        plan.push(Typing::Text(run));
    }
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> Typing {
        Typing::Text(text.encode_utf16().collect())
    }

    #[test]
    fn turns_line_breaks_and_tabs_into_keys() {
        assert_eq!(
            typing_plan("a\r\nb\nc\td"),
            [
                text("a"),
                Typing::Key(keycodes::RETURN),
                text("b"),
                Typing::Key(keycodes::RETURN),
                text("c"),
                Typing::Key(keycodes::TAB),
                text("d"),
            ]
        );
    }

    #[test]
    fn splits_long_text_without_breaking_surrogate_pairs() {
        let input = format!("{}😀中文", "x".repeat(19));
        let plan = typing_plan(&input);
        assert_eq!(plan, [text(&"x".repeat(19)), text("😀中文")]);
        for step in &plan {
            let Typing::Text(units) = step else {
                panic!("expected text")
            };
            assert!(units.len() <= MAX_TEXT_UNITS);
        }
    }

    #[test]
    fn drops_other_control_characters() {
        assert_eq!(typing_plan("a\u{7}b\u{0}"), [text("ab")]);
        assert!(typing_plan("").is_empty());
    }
}
