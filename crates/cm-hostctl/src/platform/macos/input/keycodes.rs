//! Virtual key codes of the US ANSI layout (`kVK_*` in Carbon's Events.h).
//!
//! Shortcuts go by key position, so `cmd+z` is the key labelled Z on a US keyboard whatever
//! layout is active, which matches how macOS matches menu shortcuts for Latin layouts.

use super::super::super::Key;

pub(super) const RETURN: u16 = 0x24;
pub(super) const TAB: u16 = 0x30;
pub(super) const COMMAND: u16 = 0x37;
pub(super) const SHIFT: u16 = 0x38;
pub(super) const OPTION: u16 = 0x3A;
pub(super) const CONTROL: u16 = 0x3B;

/// Keys a real keyboard reports with extra flags, which some apps look at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyKind {
    Plain,
    /// Function-row and navigation keys carry the Fn flag.
    Function,
    /// Arrow keys carry the Fn and numeric-pad flags.
    Arrow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct KeyCode {
    pub(super) code: u16,
    /// The character needs Shift on a US keyboard, like `+` or `A`.
    pub(super) needs_shift: bool,
    pub(super) kind: KeyKind,
}

impl KeyCode {
    const fn plain(code: u16) -> Self {
        Self {
            code,
            needs_shift: false,
            kind: KeyKind::Plain,
        }
    }

    const fn shifted(code: u16) -> Self {
        Self {
            code,
            needs_shift: true,
            kind: KeyKind::Plain,
        }
    }

    const fn function(code: u16) -> Self {
        Self {
            code,
            needs_shift: false,
            kind: KeyKind::Function,
        }
    }

    const fn arrow(code: u16) -> Self {
        Self {
            code,
            needs_shift: false,
            kind: KeyKind::Arrow,
        }
    }
}

/// `None` for keys a Mac keyboard does not have (F21 to F24).
pub(super) fn key_code(key: &Key) -> Option<KeyCode> {
    Some(match key {
        Key::Character(character) => return character_code(*character),
        Key::Enter => KeyCode::plain(RETURN),
        Key::Tab => KeyCode::plain(TAB),
        Key::Space => KeyCode::plain(0x31),
        Key::Backspace => KeyCode::plain(0x33),
        Key::Escape => KeyCode::plain(0x35),
        Key::CapsLock => KeyCode::plain(0x39),
        Key::Delete => KeyCode::function(0x75),
        // Macs have no Insert; Help sits in its place on extended keyboards.
        Key::Insert => KeyCode::function(0x72),
        Key::Home => KeyCode::function(0x73),
        Key::End => KeyCode::function(0x77),
        Key::PageUp => KeyCode::function(0x74),
        Key::PageDown => KeyCode::function(0x79),
        Key::Left => KeyCode::arrow(0x7B),
        Key::Right => KeyCode::arrow(0x7C),
        Key::Down => KeyCode::arrow(0x7D),
        Key::Up => KeyCode::arrow(0x7E),
        Key::Function(number) => KeyCode::function(function_code(*number)?),
    })
}

fn function_code(number: u8) -> Option<u16> {
    Some(match number {
        1 => 0x7A,
        2 => 0x78,
        3 => 0x63,
        4 => 0x76,
        5 => 0x60,
        6 => 0x61,
        7 => 0x62,
        8 => 0x64,
        9 => 0x65,
        10 => 0x6D,
        11 => 0x67,
        12 => 0x6F,
        13 => 0x69,
        14 => 0x6B,
        15 => 0x71,
        16 => 0x6A,
        17 => 0x40,
        18 => 0x4F,
        19 => 0x50,
        20 => 0x5A,
        _ => return None,
    })
}

fn character_code(character: char) -> Option<KeyCode> {
    if character.is_ascii_uppercase() {
        let base = unshifted_code(character.to_ascii_lowercase())?;
        return Some(KeyCode::shifted(base));
    }
    if let Some(code) = unshifted_code(character) {
        return Some(KeyCode::plain(code));
    }
    let base = match character {
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        '~' => '`',
        _ => return None,
    };
    unshifted_code(base).map(KeyCode::shifted)
}

fn unshifted_code(character: char) -> Option<u16> {
    Some(match character {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0B,
        'q' => 0x0C,
        'w' => 0x0D,
        'e' => 0x0E,
        'r' => 0x0F,
        'y' => 0x10,
        't' => 0x11,
        '1' => 0x12,
        '2' => 0x13,
        '3' => 0x14,
        '4' => 0x15,
        '6' => 0x16,
        '5' => 0x17,
        '=' => 0x18,
        '9' => 0x19,
        '7' => 0x1A,
        '-' => 0x1B,
        '8' => 0x1C,
        '0' => 0x1D,
        ']' => 0x1E,
        'o' => 0x1F,
        'u' => 0x20,
        '[' => 0x21,
        'i' => 0x22,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        '\'' => 0x27,
        'k' => 0x28,
        ';' => 0x29,
        '\\' => 0x2A,
        ',' => 0x2B,
        '/' => 0x2C,
        'n' => 0x2D,
        'm' => 0x2E,
        '.' => 0x2F,
        '`' => 0x32,
        ' ' => 0x31,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(key: Key) -> KeyCode {
        key_code(&key).unwrap()
    }

    #[test]
    fn maps_letters_digits_and_punctuation_by_us_position() {
        assert_eq!(code(Key::Character('a')), KeyCode::plain(0x00));
        assert_eq!(code(Key::Character('z')), KeyCode::plain(0x06));
        assert_eq!(code(Key::Character('5')), KeyCode::plain(0x17));
        assert_eq!(code(Key::Character('.')), KeyCode::plain(0x2F));
        assert_eq!(code(Key::Character('`')), KeyCode::plain(0x32));
    }

    #[test]
    fn shifted_characters_use_their_base_key_with_shift() {
        assert_eq!(code(Key::Character('+')), KeyCode::shifted(0x18));
        assert_eq!(code(Key::Character('?')), KeyCode::shifted(0x2C));
        assert_eq!(code(Key::Character('S')), KeyCode::shifted(0x01));
        assert_eq!(code(Key::Character(')')), KeyCode::shifted(0x1D));
    }

    #[test]
    fn every_printable_ascii_character_has_a_key() {
        for character in '!'..='~' {
            assert!(
                key_code(&Key::Character(character)).is_some(),
                "{character}"
            );
        }
        assert!(key_code(&Key::Character('é')).is_none());
    }

    #[test]
    fn maps_named_and_function_keys() {
        assert_eq!(code(Key::Enter).code, RETURN);
        assert_eq!(code(Key::Backspace).code, 0x33);
        assert_eq!(code(Key::Delete), KeyCode::function(0x75));
        assert_eq!(code(Key::Up), KeyCode::arrow(0x7E));
        assert_eq!(code(Key::Function(1)), KeyCode::function(0x7A));
        assert_eq!(code(Key::Function(12)), KeyCode::function(0x6F));
        assert_eq!(code(Key::Function(20)), KeyCode::function(0x5A));
        assert!(key_code(&Key::Function(21)).is_none());
        assert!(key_code(&Key::Function(0)).is_none());
    }
}
