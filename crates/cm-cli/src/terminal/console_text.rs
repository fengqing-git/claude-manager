//! Console keys arrive as UTF-16, possibly split in the middle of a character.

/// Turns UTF-16 reads into UTF-8, keeping a surrogate pair split across two reads together.
#[derive(Default)]
pub(crate) struct Utf16Input {
    pending_high: Option<u16>,
}

impl Utf16Input {
    pub(crate) fn push(&mut self, units: &[u16]) -> Vec<u8> {
        let mut joined = Vec::with_capacity(units.len() + 1);
        joined.extend(self.pending_high.take());
        joined.extend_from_slice(units);
        if joined.last().is_some_and(|&unit| is_high_surrogate(unit)) {
            self.pending_high = joined.pop();
        }
        String::from_utf16_lossy(&joined).into_bytes()
    }
}

fn is_high_surrogate(unit: u16) -> bool {
    (0xD800..=0xDBFF).contains(&unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_a_surrogate_pair_split_across_reads() {
        let mut input = Utf16Input::default();
        let emoji: Vec<u16> = "a😀".encode_utf16().collect();
        assert_eq!(input.push(&emoji[..2]), b"a");
        assert_eq!(input.push(&emoji[2..]), "😀".as_bytes());
    }

    #[test]
    fn replaces_lone_surrogates_without_losing_following_input() {
        let mut input = Utf16Input::default();
        assert_eq!(input.push(&[0xDC00, 0x0062]), "\u{FFFD}b".as_bytes());
        assert_eq!(input.push(&[0xD83D]), b"");
        assert_eq!(input.push(&[0x0063]), "\u{FFFD}c".as_bytes());
    }

    #[test]
    fn preserves_control_keys_and_escape_sequences() {
        let mut input = Utf16Input::default();
        let keys: Vec<u16> = "\u{1a}\u{3}\u{1b}v\u{1b}[A".encode_utf16().collect();
        assert_eq!(input.push(&keys), b"\x1a\x03\x1bv\x1b[A");
    }
}
