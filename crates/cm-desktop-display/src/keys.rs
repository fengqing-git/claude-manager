//! Keys held down and the XKB modifier state they make, for the US keymap in `assets/`
//! (its `modifier_map`: Shift, Lock, Control, Mod1 = Alt, Mod2 = Num Lock, Mod4 = Super).

use std::collections::BTreeSet;

/// The keymap clients get, as `xkbcli compile-keymap --layout us` writes it.
pub(crate) const KEYMAP: &str = include_str!("../assets/keymap-us.xkb");

const SHIFT: u32 = 1 << 0;
const LOCK: u32 = 1 << 1;
const CONTROL: u32 = 1 << 2;
const MOD1: u32 = 1 << 3;
const MOD2: u32 = 1 << 4;
const MOD4: u32 = 1 << 6;

const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_RIGHTSHIFT: u32 = 54;
const KEY_LEFTALT: u32 = 56;
const KEY_CAPSLOCK: u32 = 58;
const KEY_NUMLOCK: u32 = 69;
const KEY_RIGHTCTRL: u32 = 97;
const KEY_RIGHTALT: u32 = 100;
const KEY_LEFTMETA: u32 = 125;
const KEY_RIGHTMETA: u32 = 126;

/// The highest Linux key code the keymap names (its keycodes run to 255 + 8).
pub(crate) const MAX_KEY_CODE: u32 = 247;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ModifierState {
    pub depressed: u32,
    pub latched: u32,
    pub locked: u32,
    pub group: u32,
}

#[derive(Debug, Default)]
pub(crate) struct Keys {
    pressed: BTreeSet<u32>,
    locked: u32,
}

/// What a key event changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyChange {
    /// False for a press of a key already down or a release of one that is not.
    pub is_new: bool,
    pub modifiers_changed: bool,
}

impl Keys {
    pub fn key(&mut self, code: u32, pressed: bool) -> KeyChange {
        let before = self.modifiers();
        let is_new = if pressed {
            self.pressed.insert(code)
        } else {
            self.pressed.remove(&code)
        };
        if is_new && pressed {
            match code {
                KEY_CAPSLOCK => self.locked ^= LOCK,
                KEY_NUMLOCK => self.locked ^= MOD2,
                _ => {}
            }
        }
        KeyChange {
            is_new,
            modifiers_changed: self.modifiers() != before,
        }
    }

    /// The keys down now, for `wl_keyboard.enter`.
    pub fn pressed(&self) -> impl Iterator<Item = u32> + '_ {
        self.pressed.iter().copied()
    }

    pub fn modifiers(&self) -> ModifierState {
        let depressed = self.pressed.iter().fold(0, |mask, code| {
            mask | match *code {
                KEY_LEFTSHIFT | KEY_RIGHTSHIFT => SHIFT,
                KEY_LEFTCTRL | KEY_RIGHTCTRL => CONTROL,
                KEY_LEFTALT | KEY_RIGHTALT => MOD1,
                KEY_LEFTMETA | KEY_RIGHTMETA => MOD4,
                KEY_CAPSLOCK => LOCK,
                KEY_NUMLOCK => MOD2,
                _ => 0,
            }
        });
        ModifierState {
            depressed,
            latched: 0,
            locked: self.locked,
            group: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_held_modifiers() {
        let mut keys = Keys::default();
        assert!(keys.key(KEY_LEFTSHIFT, true).modifiers_changed);
        assert!(keys.key(KEY_RIGHTCTRL, true).modifiers_changed);
        assert_eq!(keys.modifiers().depressed, SHIFT | CONTROL);
        assert!(!keys.key(30, true).modifiers_changed);
        keys.key(KEY_LEFTSHIFT, false);
        assert_eq!(keys.modifiers().depressed, CONTROL);
        assert_eq!(keys.pressed().collect::<Vec<_>>(), vec![30, KEY_RIGHTCTRL]);
    }

    #[test]
    fn caps_lock_toggles_on_press() {
        let mut keys = Keys::default();
        keys.key(KEY_CAPSLOCK, true);
        keys.key(KEY_CAPSLOCK, false);
        assert_eq!(keys.modifiers().locked, LOCK);
        keys.key(KEY_CAPSLOCK, true);
        keys.key(KEY_CAPSLOCK, false);
        assert_eq!(keys.modifiers().locked, 0);
    }

    #[test]
    fn ignores_repeated_presses_and_stray_releases() {
        let mut keys = Keys::default();
        assert!(keys.key(30, true).is_new);
        assert!(!keys.key(30, true).is_new);
        assert!(keys.key(30, false).is_new);
        assert!(!keys.key(30, false).is_new);
    }

    #[test]
    fn the_keymap_maps_modifiers_as_assumed() {
        let lines: Vec<&str> = KEYMAP
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with("modifier_map"))
            .collect();
        let has = |modifier: &str, key: &str| {
            lines
                .iter()
                .any(|line| line.contains(modifier) && line.contains(key))
        };
        assert!(has("Shift", "<LFSH>"));
        assert!(has("Lock", "<CAPS>"));
        assert!(has("Control", "<LCTL>"));
        assert!(has("Mod1", "<LALT>"));
        assert!(has("Mod2", "<NMLK>"));
        assert!(has("Mod4", "<LWIN>"));
        assert!(has("Mod1", "<RALT>"));
    }

    #[test]
    fn the_keymap_numbers_keys_as_linux_does_plus_eight() {
        let code_of = |name: &str| {
            KEYMAP.lines().find_map(|line| {
                let (key, code) = line.trim().split_once('=')?;
                (key.trim() == name)
                    .then(|| code.trim().trim_end_matches(';').parse::<u32>().ok())?
            })
        };
        for (name, code) in [
            ("<LCTL>", KEY_LEFTCTRL),
            ("<LFSH>", KEY_LEFTSHIFT),
            ("<RTSH>", KEY_RIGHTSHIFT),
            ("<LALT>", KEY_LEFTALT),
            ("<CAPS>", KEY_CAPSLOCK),
            ("<NMLK>", KEY_NUMLOCK),
            ("<RCTL>", KEY_RIGHTCTRL),
            ("<RALT>", KEY_RIGHTALT),
            ("<LWIN>", KEY_LEFTMETA),
            ("<RWIN>", KEY_RIGHTMETA),
        ] {
            assert_eq!(code_of(name), Some(code + 8), "{name}");
        }
    }
}
