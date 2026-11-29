//! The terminal modes a session's program turned on and has not turned off, read from what it
//! writes. A program that ends without putting them back, because it crashed or the account
//! stopped under it, would leave this terminal on the alternate screen with the mouse
//! reported as input; the relay puts them back for it.

/// Most bytes of one control sequence kept while it is incomplete; longer ones are not ours.
const MAX_SEQUENCE: usize = 64;
/// DEC private modes that leave a shell unusable when left on.
const MODES: &[u16] = &[
    1049, 1047, 47, // alternate screen
    1000, 1002, 1003, 1005, 1006, 1015, 1016, // mouse reporting
    1004, // focus reports
    2004, // bracketed paste
    2026, // synchronized output, which holds back drawing
];
const CURSOR_SHOWN: u16 = 25;

#[derive(Debug, Default)]
enum State {
    #[default]
    Ground,
    Escape,
    Control(Vec<u8>),
}

#[derive(Debug, Default)]
pub(crate) struct ScreenModes {
    state: State,
    on: Vec<u16>,
    is_cursor_hidden: bool,
    /// Keyboard enhancement levels pushed (kitty's `CSI > flags u`) and not popped.
    keyboard_levels: usize,
}

impl ScreenModes {
    pub(crate) fn observe(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.state = match std::mem::take(&mut self.state) {
                State::Ground if byte == 0x1b => State::Escape,
                State::Ground => State::Ground,
                State::Escape if byte == b'[' => State::Control(Vec::new()),
                State::Escape if byte == b'c' => {
                    *self = Self::default();
                    State::Ground
                }
                State::Escape if byte == 0x1b => State::Escape,
                State::Escape => State::Ground,
                State::Control(mut sequence) => match byte {
                    0x40..=0x7e => {
                        self.finish(&sequence, byte);
                        State::Ground
                    }
                    0x20..=0x3f if sequence.len() < MAX_SEQUENCE => {
                        sequence.push(byte);
                        State::Control(sequence)
                    }
                    0x1b => State::Escape,
                    _ => State::Ground,
                },
            };
        }
    }

    fn finish(&mut self, sequence: &[u8], last: u8) {
        let numbers = |text: &[u8]| -> Vec<u16> {
            text.split(|&byte| byte == b';')
                .filter_map(|part| std::str::from_utf8(part).ok()?.parse::<u16>().ok())
                .collect()
        };
        match (sequence.first(), last) {
            (Some(b'?'), b'h' | b'l') => {
                let is_on = last == b'h';
                for mode in numbers(&sequence[1..]) {
                    if mode == CURSOR_SHOWN {
                        self.is_cursor_hidden = !is_on;
                    } else if MODES.contains(&mode) {
                        self.on.retain(|&other| other != mode);
                        if is_on {
                            self.on.push(mode);
                        }
                    }
                }
            }
            (Some(b'>'), b'u') => self.keyboard_levels += 1,
            (Some(b'<'), b'u') => {
                let popped = numbers(&sequence[1..]).first().copied().unwrap_or(1);
                self.keyboard_levels = self
                    .keyboard_levels
                    .saturating_sub(usize::from(popped.max(1)));
            }
            _ => {}
        }
    }

    /// What puts the terminal back, newest first; empty when nothing was left on.
    pub(crate) fn restore(&self) -> String {
        let mut text = String::new();
        if self.keyboard_levels > 0 {
            text.push_str(&format!("\x1b[<{}u", self.keyboard_levels));
        }
        for mode in self.on.iter().rev() {
            text.push_str(&format!("\x1b[?{mode}l"));
        }
        if self.is_cursor_hidden {
            text.push_str("\x1b[?25h");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(chunks: &[&[u8]]) -> String {
        let mut modes = ScreenModes::default();
        for chunk in chunks {
            modes.observe(chunk);
        }
        modes.restore()
    }

    #[test]
    fn a_program_that_tidies_up_leaves_nothing_to_do() {
        assert_eq!(
            after(&[
                b"\x1b[?1049h\x1b[?1000h\x1b[?1006h\x1b[?25lhi",
                b"\x1b[?1006l\x1b[?1000l\x1b[?25h\x1b[?1049l"
            ]),
            ""
        );
        assert_eq!(after(&[b"plain text \x1b[31mred\x1b[0m"]), "");
    }

    #[test]
    fn modes_left_on_are_turned_off_newest_first() {
        assert_eq!(
            after(&[b"\x1b[?1049h\x1b[?1000;1006h\x1b[?2004h\x1b[?25l"]),
            "\x1b[?2004l\x1b[?1006l\x1b[?1000l\x1b[?1049l\x1b[?25h"
        );
    }

    #[test]
    fn sequences_split_across_chunks_still_count() {
        assert_eq!(after(&[b"\x1b", b"[?10", b"49h"]), "\x1b[?1049l");
    }

    #[test]
    fn keyboard_levels_pushed_are_popped() {
        assert_eq!(after(&[b"\x1b[>1u\x1b[>3u\x1b[<u"]), "\x1b[<1u");
        assert_eq!(after(&[b"\x1b[>1u\x1b[<5u"]), "");
    }

    #[test]
    fn a_full_reset_forgets_everything_and_other_modes_are_not_ours() {
        assert_eq!(after(&[b"\x1b[?1049h\x1bc"]), "");
        assert_eq!(after(&[b"\x1b[?7l\x1b[?12h"]), "");
    }

    #[test]
    fn overlong_or_broken_sequences_are_dropped() {
        let mut long = b"\x1b[?".to_vec();
        long.extend(std::iter::repeat_n(b'1', 100));
        long.push(b'h');
        assert_eq!(after(&[&long]), "");
        assert_eq!(after(&[b"\x1b[?1049\x07h"]), "");
    }
}
