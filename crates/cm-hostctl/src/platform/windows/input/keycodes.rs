//! Which virtual keys produce a key or a piece of text, on the US layout the tools speak.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_BACK, VK_CAPITAL, VK_CONTROL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_HOME, VK_INSERT, VK_LEFT, VK_LWIN, VK_MENU, VK_NEXT, VK_OEM_1, VK_OEM_2, VK_OEM_3, VK_OEM_4,
    VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD, VK_OEM_PLUS, VK_PRIOR,
    VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};

use crate::platform::{Key, Modifiers};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct KeyCode {
    pub(super) key: VIRTUAL_KEY,
    pub(super) needs_shift: bool,
    /// Sent with the E0 prefix: the arrow and navigation block, and the Windows key.
    pub(super) is_extended: bool,
}

impl KeyCode {
    const fn plain(key: VIRTUAL_KEY) -> Self {
        Self {
            key,
            needs_shift: false,
            is_extended: false,
        }
    }

    const fn extended(key: VIRTUAL_KEY) -> Self {
        Self {
            key,
            needs_shift: false,
            is_extended: true,
        }
    }
}

pub(super) const SHIFT: KeyCode = KeyCode::plain(VK_SHIFT);

/// One stroke of typed text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stroke {
    /// A UTF-16 code unit delivered as-is (KEYEVENTF_UNICODE), whatever the layout.
    Unit(u16),
    /// A real key, for characters apps expect as keys rather than as characters.
    Key(KeyCode),
}

/// Shifted symbols of the US layout and the key under each.
const US_SYMBOLS: [(char, VIRTUAL_KEY, bool); 32] = [
    (')', VIRTUAL_KEY(b'0' as u16), true),
    ('!', VIRTUAL_KEY(b'1' as u16), true),
    ('@', VIRTUAL_KEY(b'2' as u16), true),
    ('#', VIRTUAL_KEY(b'3' as u16), true),
    ('$', VIRTUAL_KEY(b'4' as u16), true),
    ('%', VIRTUAL_KEY(b'5' as u16), true),
    ('^', VIRTUAL_KEY(b'6' as u16), true),
    ('&', VIRTUAL_KEY(b'7' as u16), true),
    ('*', VIRTUAL_KEY(b'8' as u16), true),
    ('(', VIRTUAL_KEY(b'9' as u16), true),
    ('`', VK_OEM_3, false),
    ('~', VK_OEM_3, true),
    ('-', VK_OEM_MINUS, false),
    ('_', VK_OEM_MINUS, true),
    ('=', VK_OEM_PLUS, false),
    ('+', VK_OEM_PLUS, true),
    ('[', VK_OEM_4, false),
    ('{', VK_OEM_4, true),
    (']', VK_OEM_6, false),
    ('}', VK_OEM_6, true),
    ('\\', VK_OEM_5, false),
    ('|', VK_OEM_5, true),
    (';', VK_OEM_1, false),
    (':', VK_OEM_1, true),
    ('\'', VK_OEM_7, false),
    ('"', VK_OEM_7, true),
    (',', VK_OEM_COMMA, false),
    ('<', VK_OEM_COMMA, true),
    ('.', VK_OEM_PERIOD, false),
    ('>', VK_OEM_PERIOD, true),
    ('/', VK_OEM_2, false),
    ('?', VK_OEM_2, true),
];

pub(super) fn key_code(key: &Key) -> Option<KeyCode> {
    Some(match key {
        Key::Character(character) => return character_code(*character),
        Key::Enter => KeyCode::plain(VK_RETURN),
        Key::Tab => KeyCode::plain(VK_TAB),
        Key::Space => KeyCode::plain(VK_SPACE),
        Key::Backspace => KeyCode::plain(VK_BACK),
        Key::Delete => KeyCode::extended(VK_DELETE),
        Key::Escape => KeyCode::plain(VK_ESCAPE),
        Key::Up => KeyCode::extended(VK_UP),
        Key::Down => KeyCode::extended(VK_DOWN),
        Key::Left => KeyCode::extended(VK_LEFT),
        Key::Right => KeyCode::extended(VK_RIGHT),
        Key::Home => KeyCode::extended(VK_HOME),
        Key::End => KeyCode::extended(VK_END),
        Key::PageUp => KeyCode::extended(VK_PRIOR),
        Key::PageDown => KeyCode::extended(VK_NEXT),
        Key::Insert => KeyCode::extended(VK_INSERT),
        Key::CapsLock => KeyCode::plain(VK_CAPITAL),
        Key::Function(number @ 1..=24) => {
            KeyCode::plain(VIRTUAL_KEY(VK_F1.0 + u16::from(*number) - 1))
        }
        Key::Function(_) => return None,
    })
}

fn character_code(character: char) -> Option<KeyCode> {
    let (key, needs_shift) = match character {
        // Virtual-key codes of letters and digits are their uppercase ASCII codes.
        'a'..='z' => (VIRTUAL_KEY(character.to_ascii_uppercase() as u16), false),
        'A'..='Z' | '0'..='9' => (
            VIRTUAL_KEY(character as u16),
            character.is_ascii_uppercase(),
        ),
        ' ' => (VK_SPACE, false),
        _ => US_SYMBOLS
            .iter()
            .find(|(symbol, _, _)| *symbol == character)
            .map(|&(_, key, needs_shift)| (key, needs_shift))?,
    };
    Some(KeyCode {
        key,
        needs_shift,
        is_extended: false,
    })
}

/// Modifier keys in the order they go down (and, reversed, come up).
pub(super) fn modifier_codes(modifiers: Modifiers) -> Vec<KeyCode> {
    [
        (modifiers.control, KeyCode::plain(VK_CONTROL)),
        (modifiers.alt, KeyCode::plain(VK_MENU)),
        (modifiers.shift, SHIFT),
        (modifiers.meta, KeyCode::extended(VK_LWIN)),
    ]
    .into_iter()
    .filter_map(|(is_held, code)| is_held.then_some(code))
    .collect()
}

/// Line breaks and tabs go as Enter and Tab, which is what editors act on; everything
/// else goes as UTF-16 units, so text arrives exactly, whatever the keyboard layout or IME.
pub(super) fn text_strokes(text: &str) -> Vec<Stroke> {
    let mut strokes = Vec::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                characters.next_if_eq(&'\n');
                strokes.push(Stroke::Key(KeyCode::plain(VK_RETURN)));
            }
            '\n' => strokes.push(Stroke::Key(KeyCode::plain(VK_RETURN))),
            '\t' => strokes.push(Stroke::Key(KeyCode::plain(VK_TAB))),
            _ => {
                let mut units = [0u16; 2];
                strokes.extend(
                    character
                        .encode_utf16(&mut units)
                        .iter()
                        .map(|&unit| Stroke::Unit(unit)),
                );
            }
        }
    }
    strokes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(key: Key) -> KeyCode {
        key_code(&key).unwrap()
    }

    #[test]
    fn maps_letters_digits_and_shifted_symbols_like_a_us_keyboard() {
        assert_eq!(code(Key::Character('s')), KeyCode::plain(VIRTUAL_KEY(0x53)));
        assert_eq!(code(Key::Character('7')), KeyCode::plain(VIRTUAL_KEY(0x37)));
        let plus = code(Key::Character('+'));
        assert_eq!((plus.key, plus.needs_shift), (VK_OEM_PLUS, true));
        let period = code(Key::Character('.'));
        assert_eq!((period.key, period.needs_shift), (VK_OEM_PERIOD, false));
        let question = code(Key::Character('?'));
        assert_eq!((question.key, question.needs_shift), (VK_OEM_2, true));
        assert!(code(Key::Character('A')).needs_shift);
        assert_eq!(key_code(&Key::Character('é')), None);
    }

    #[test]
    fn covers_every_printable_ascii_character() {
        for character in (b'!'..=b'~').map(char::from) {
            assert!(
                key_code(&Key::Character(character)).is_some(),
                "no key for {character:?}"
            );
        }
    }

    #[test]
    fn marks_navigation_keys_extended_and_numbers_function_keys() {
        assert!(code(Key::Left).is_extended);
        assert!(code(Key::Delete).is_extended);
        assert!(!code(Key::Enter).is_extended);
        assert_eq!(code(Key::Function(1)).key, VK_F1);
        assert_eq!(code(Key::Function(24)).key, VIRTUAL_KEY(0x87));
        assert_eq!(key_code(&Key::Function(25)), None);
    }

    #[test]
    fn presses_modifiers_in_a_fixed_order_with_the_windows_key_for_meta() {
        let all = Modifiers {
            shift: true,
            control: true,
            alt: true,
            meta: true,
        };
        let keys: Vec<VIRTUAL_KEY> = modifier_codes(all).iter().map(|code| code.key).collect();
        assert_eq!(keys, [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN]);
        assert!(modifier_codes(Modifiers::default()).is_empty());
    }

    #[test]
    fn types_line_breaks_as_enter_and_emoji_as_surrogate_pairs() {
        let enter = Stroke::Key(KeyCode::plain(VK_RETURN));
        assert_eq!(
            text_strokes("a\r\nb\nc"),
            [
                Stroke::Unit(0x61),
                enter,
                Stroke::Unit(0x62),
                enter,
                Stroke::Unit(0x63)
            ]
        );
        assert_eq!(
            text_strokes("中😀"),
            [
                Stroke::Unit(0x4E2D),
                Stroke::Unit(0xD83D),
                Stroke::Unit(0xDE00)
            ]
        );
        assert_eq!(text_strokes("\t"), [Stroke::Key(KeyCode::plain(VK_TAB))]);
    }
}
