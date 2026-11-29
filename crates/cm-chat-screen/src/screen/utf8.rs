//! Holding back a character the program's output split between two pieces.
//!
//! vte 0.15 loses up to two characters after a UTF-8 sequence that one `process` call started and
//! the next finished: it consumes them while completing the sequence. `·` U+00B7, a space and
//! `思` split after the first byte read as `·思`. A piece's unfinished last sequence therefore
//! waits for the rest before the parser sees it.

/// How many bytes at the end of `bytes` start a UTF-8 sequence that is not finished yet: cut
/// there, a piece of output ends between characters. Bytes that start no character count as
/// whole ones, so it is never more than 3.
pub fn incomplete_tail(bytes: &[u8]) -> usize {
    for back in 1..=bytes.len().min(3) {
        let byte = bytes[bytes.len() - back];
        if byte & 0b1100_0000 == 0b1000_0000 {
            continue;
        }
        let length = match byte {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => return 0,
        };
        return if length > back { back } else { 0 };
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_back_only_the_start_of_an_unfinished_character() {
        assert_eq!(incomplete_tail(b""), 0);
        assert_eq!(incomplete_tail(b"abc"), 0);
        assert_eq!(incomplete_tail(b"a\xc2"), 1);
        assert_eq!(incomplete_tail(b"a\xe6\x80"), 2);
        assert_eq!(incomplete_tail(b"x\xf0\x9f\x98"), 3);
        assert_eq!(incomplete_tail(b"\xe6\x80\x9d"), 0);
        assert_eq!(incomplete_tail("😀".as_bytes()), 0);
    }

    #[test]
    fn hands_on_bytes_that_start_no_character() {
        assert_eq!(incomplete_tail(b"\x80\x80\x80"), 0);
        assert_eq!(incomplete_tail(b"a\xff"), 0);
        assert_eq!(incomplete_tail(b"a\xc0"), 0);
        assert_eq!(incomplete_tail(b"a\xf5\x80"), 0);
    }
}
