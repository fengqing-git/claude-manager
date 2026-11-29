//! Where the output stands between escape sequences, following vte 0.15's state machine only as
//! far as telling its ground state from the inside of a sequence. A second parser started in
//! the ground state reads what follows exactly as the screen's own does, so `freshness` starts
//! one only there.

const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1A;
const ESC: u8 = 0x1B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EscapeState {
    Ground,
    Escape,
    EscapeIntermediate,
    Csi,
    Osc,
    /// DCS, SOS, PM and APC strings. vte also ends a DCS that reached its data at a raw 0x9C;
    /// this waits for the next ESC, CAN or SUB instead, which only puts the start of a parser off.
    String,
}

impl EscapeState {
    /// The state after `bytes`, coming from this one.
    pub(crate) fn after(self, bytes: &[u8]) -> Self {
        // ESC starts a sequence and CAN or SUB ends one wherever vte is, so only what follows
        // the last of them matters.
        let (mut state, rest) = match bytes
            .iter()
            .rposition(|&byte| matches!(byte, ESC | CAN | SUB))
        {
            Some(at) if bytes[at] == ESC => (Self::Escape, &bytes[at + 1..]),
            Some(at) => (Self::Ground, &bytes[at + 1..]),
            None => (self, bytes),
        };
        for &byte in rest {
            if state == Self::Ground {
                // Without an ESC nothing leaves the ground state.
                break;
            }
            state = state.next(byte);
        }
        state
    }

    /// Where `bytes`, coming from this state, start the escape sequence they end inside; `None`
    /// when they end between sequences or inside one that started before them. An ESC starts a
    /// sequence wherever vte is, so a fresh parser reads on from there as this one does.
    pub(crate) fn unfinished_start(self, bytes: &[u8]) -> Option<usize> {
        if self.after(bytes) == Self::Ground {
            return None;
        }
        bytes.iter().rposition(|&byte| byte == ESC)
    }

    /// One byte that is not ESC, CAN or SUB. C0 controls inside a sequence run without ending
    /// it; DEL and bytes above 0x7F inside one are ignored.
    fn next(self, byte: u8) -> Self {
        match self {
            Self::Ground => Self::Ground,
            Self::Escape => match byte {
                0x20..=0x2F => Self::EscapeIntermediate,
                b'P' | b'X' | b'^' | b'_' => Self::String,
                b'[' => Self::Csi,
                b']' => Self::Osc,
                0x30..=0x7E => Self::Ground,
                _ => Self::Escape,
            },
            Self::EscapeIntermediate => match byte {
                0x30..=0x7E => Self::Ground,
                _ => Self::EscapeIntermediate,
            },
            Self::Csi => match byte {
                0x40..=0x7E => Self::Ground,
                _ => Self::Csi,
            },
            Self::Osc if byte == BEL => Self::Ground,
            Self::Osc => Self::Osc,
            Self::String => Self::String,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use EscapeState::*;

    fn state_of(bytes: &[u8]) -> EscapeState {
        Ground.after(bytes)
    }

    #[test]
    fn is_on_the_ground_between_text_controls_and_finished_sequences() {
        for bytes in [
            &b""[..],
            b"plain text\r\n",
            b"\x1b[38;5;100mred\x1b[0m",
            b"\x1b[?2026h\x1b[2K\x1b[1A",
            b"\x1b]0;title\x07after",
            b"\x1b]8;;url\x1b\\link",
            b"\x1b(B\x1b7\x1b8\x1bM",
            b"\x1bP1$r\x1b\\",
            "中文 · emoji 😀".as_bytes(),
        ] {
            assert_eq!(state_of(bytes), Ground, "{bytes:?}");
        }
    }

    #[test]
    fn is_inside_a_sequence_the_piece_ends_in() {
        assert_eq!(state_of(b"text\x1b"), Escape);
        assert_eq!(state_of(b"\x1b("), EscapeIntermediate);
        assert_eq!(state_of(b"\x1b[3"), Csi);
        assert_eq!(state_of(b"\x1b[38;5;1"), Csi);
        assert_eq!(state_of(b"\x1b[1\n"), Csi, "a line feed runs inside a CSI");
        assert_eq!(state_of(b"\x1b]0;tit"), Osc);
        assert_eq!(state_of(b"\x1bPq#0;2;0"), String);
        assert_eq!(state_of(b"\x1b_payload"), String);
    }

    #[test]
    fn follows_a_sequence_over_several_pieces() {
        let state = state_of(b"a\x1b[3");
        assert_eq!(state.after(b"8;5"), Csi);
        assert_eq!(state.after(b"8;5;100m"), Ground);
        assert_eq!(state_of(b"\x1b]0;").after(b"title").after(b"\x07"), Ground);
        assert_eq!(state_of(b"\x1b").after(b"["), Csi);
        assert_eq!(state_of(b"\x1b").after(b"7"), Ground);
    }

    #[test]
    fn ends_any_sequence_at_can_or_sub() {
        assert_eq!(state_of(b"\x1b[12\x18"), Ground);
        assert_eq!(state_of(b"\x1b]0;x\x1a"), Ground);
        assert_eq!(state_of(b"\x1bPdata").after(b"\x18text"), Ground);
    }

    #[test]
    fn stays_inside_a_string_until_its_terminator() {
        // Only BEL, ESC, CAN or SUB end an OSC; the bytes of a UTF-8 title do not.
        assert_eq!(state_of("\x1b]0;標題 [m".as_bytes()), Osc);
        assert_eq!(state_of(b"\x1bPq\x9c"), String, "waits past a raw 0x9C");
    }

    #[test]
    fn finds_where_an_unfinished_sequence_starts() {
        assert_eq!(Ground.unfinished_start(b"text\x1b[1mbold"), None);
        assert_eq!(Ground.unfinished_start(b"a\x1b[1mb\x1b[38;5"), Some(6));
        assert_eq!(Ground.unfinished_start(b"\x1b]0;title"), Some(0));
        assert_eq!(
            Ground.unfinished_start(b"\x1b]0;title\x1b"),
            Some(9),
            "the ESC that may start ST"
        );
        assert_eq!(Ground.unfinished_start(b"\x1b[3\x18\x1b("), Some(4));
        assert_eq!(Ground.unfinished_start(b"\x1b[3\x18"), None);
        let inside = state_of(b"\x1b]0;");
        assert_eq!(
            inside.unfinished_start(b"long title"),
            None,
            "started before"
        );
        assert_eq!(inside.unfinished_start(b"title\x07"), None);
    }
}
