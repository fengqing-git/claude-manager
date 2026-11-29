//! Key combinations as Claude writes them: `cmd+s`, `ctrl+shift+t`, `enter`, `f5`.

use super::{Key, KeyCombo, Modifiers};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum KeyError {
    #[error("empty key combination")]
    Empty,
    #[error("unknown key `{0}`")]
    Unknown(String),
    #[error("`{0}` names more than one key; give one key plus modifiers")]
    SeveralKeys(String),
    #[error("`{0}` has modifiers but no key")]
    OnlyModifiers(String),
}

pub(crate) fn parse_key_combo(text: &str) -> Result<KeyCombo, KeyError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(KeyError::Empty);
    }
    let mut modifiers = Modifiers::default();
    let mut key = None;
    // A trailing "+" is the plus key itself, as in "cmd++".
    let (body, plus_key) = match text.strip_suffix("++") {
        Some(body) => (body, true),
        None if text == "+" => ("", true),
        None => (text, false),
    };
    for part in body.split('+').filter(|part| !part.is_empty()) {
        let name = part.trim().to_ascii_lowercase();
        if let Some(set) = modifier(&name) {
            set(&mut modifiers);
            continue;
        }
        let named = named_key(&name).ok_or_else(|| KeyError::Unknown(part.trim().to_owned()))?;
        if key.replace(named).is_some() {
            return Err(KeyError::SeveralKeys(text.to_owned()));
        }
    }
    if plus_key && key.replace(Key::Character('+')).is_some() {
        return Err(KeyError::SeveralKeys(text.to_owned()));
    }
    let key = key.ok_or_else(|| KeyError::OnlyModifiers(text.to_owned()))?;
    Ok(KeyCombo { modifiers, key })
}

fn modifier(name: &str) -> Option<fn(&mut Modifiers)> {
    Some(match name {
        "shift" => |modifiers| modifiers.shift = true,
        "ctrl" | "control" => |modifiers| modifiers.control = true,
        "alt" | "option" | "opt" => |modifiers| modifiers.alt = true,
        "cmd" | "command" | "meta" | "super" | "win" | "windows" => {
            |modifiers| modifiers.meta = true
        }
        _ => return None,
    })
}

fn named_key(name: &str) -> Option<Key> {
    let key = match name {
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "escape" | "esc" => Key::Escape,
        "up" | "arrowup" => Key::Up,
        "down" | "arrowdown" => Key::Down,
        "left" | "arrowleft" => Key::Left,
        "right" | "arrowright" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" => Key::PageUp,
        "pagedown" | "pgdn" => Key::PageDown,
        "insert" | "ins" => Key::Insert,
        "capslock" => Key::CapsLock,
        _ => {
            if let Some(number) = name
                .strip_prefix('f')
                .and_then(|rest| rest.parse::<u8>().ok())
                && (1..=24).contains(&number)
            {
                return Some(Key::Function(number));
            }
            let mut characters = name.chars();
            let (Some(character), None) = (characters.next(), characters.next()) else {
                return None;
            };
            if !character.is_ascii_graphic() {
                return None;
            }
            Key::Character(character)
        }
    };
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(modifiers: Modifiers, key: Key) -> KeyCombo {
        KeyCombo { modifiers, key }
    }

    #[test]
    fn reads_modifiers_in_any_order_and_case() {
        let parsed = parse_key_combo("Shift+CMD+s").unwrap();
        assert_eq!(
            parsed,
            combo(
                Modifiers {
                    shift: true,
                    meta: true,
                    ..Modifiers::default()
                },
                Key::Character('s')
            )
        );
        assert_eq!(parse_key_combo("ctrl+alt+delete").unwrap().key, Key::Delete);
        assert!(parse_key_combo("option+left").unwrap().modifiers.alt);
    }

    #[test]
    fn reads_named_and_function_keys() {
        assert_eq!(parse_key_combo("enter").unwrap().key, Key::Enter);
        assert_eq!(parse_key_combo("F12").unwrap().key, Key::Function(12));
        assert_eq!(parse_key_combo("pagedown").unwrap().key, Key::PageDown);
        assert_eq!(parse_key_combo("cmd++").unwrap().key, Key::Character('+'));
        assert_eq!(parse_key_combo("cmd+.").unwrap().key, Key::Character('.'));
    }

    #[test]
    fn refuses_what_is_not_one_key() {
        assert_eq!(parse_key_combo(" "), Err(KeyError::Empty));
        assert_eq!(
            parse_key_combo("cmd+shift"),
            Err(KeyError::OnlyModifiers("cmd+shift".into()))
        );
        assert!(matches!(
            parse_key_combo("a+b"),
            Err(KeyError::SeveralKeys(_))
        ));
        assert!(matches!(parse_key_combo("f25"), Err(KeyError::Unknown(_))));
        assert!(matches!(
            parse_key_combo("cmd+中"),
            Err(KeyError::Unknown(_))
        ));
    }
}
