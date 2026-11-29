/// Splits the bridge's bytes into whole lines, dropping any line longer than the limit and
/// picking up again at the next one (`LineSplitter` in `protocol.ts`). The limit counts UTF-16
/// units of the decoded text, as the desktop did; invalid UTF-8 becomes U+FFFD, as
/// `TextDecoder` makes it.
#[derive(Debug)]
pub struct LineSplitter {
    limit: usize,
    partial: Vec<u8>,
    /// UTF-16 units in `partial`, counted as its bytes arrive.
    partial_units: usize,
    is_skipping: bool,
}

impl Default for LineSplitter {
    fn default() -> Self {
        Self::new(Self::DEFAULT_LIMIT)
    }
}

impl LineSplitter {
    pub const DEFAULT_LIMIT: usize = 2 * 1024 * 1024;

    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            partial: Vec::new(),
            partial_units: 0,
            is_skipping: false,
        }
    }

    /// The lines `bytes` completes, in order.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut complete = Vec::new();
        let mut rest = bytes;
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            self.extend(&rest[..end]);
            let line = std::mem::take(&mut self.partial);
            self.partial_units = 0;
            if self.is_skipping {
                self.is_skipping = false;
            } else {
                let text = String::from_utf8_lossy(&line);
                if super::values::utf16_len(&text) <= self.limit {
                    complete.push(text.into_owned());
                }
            }
            rest = &rest[end + 1..];
        }
        self.extend(rest);
        // Valid UTF-8 takes at most three bytes a unit: the byte bound only stops invalid input.
        if self.partial_units > self.limit || self.partial.len() > self.limit.saturating_mul(3) {
            self.partial = Vec::new();
            self.partial_units = 0;
            self.is_skipping = true;
        }
        complete
    }

    fn extend(&mut self, bytes: &[u8]) {
        self.partial_units += bytes
            .iter()
            .map(|byte| match byte {
                0x80..=0xbf => 0,
                0xf0..=0xff => 2,
                _ => 1,
            })
            .sum::<usize>();
        self.partial.extend_from_slice(bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_lines_split_across_chunks_multi_byte_characters_included() {
        let mut splitter = LineSplitter::default();
        let bytes = "你好\nsecond".as_bytes();
        assert!(splitter.push(&bytes[..2]).is_empty());
        assert_eq!(splitter.push(&bytes[2..]), ["你好"]);
        assert_eq!(splitter.push(b" line\n"), ["second line"]);
    }

    #[test]
    fn drops_a_line_past_the_limit_and_recovers_at_the_next_one() {
        let mut splitter = LineSplitter::new(8);
        assert!(splitter.push(b"0123456789abcdef").is_empty());
        assert_eq!(splitter.push(b"more\nok\n"), ["ok"]);
    }

    #[test]
    fn counts_the_limit_in_units_of_text_not_bytes() {
        let mut splitter = LineSplitter::new(2);
        assert_eq!(
            splitter.push("你好\n😀\n你好嗎\n".as_bytes()),
            ["你好", "😀"]
        );
    }

    #[test]
    fn reads_invalid_bytes_as_replacement_characters() {
        let mut splitter = LineSplitter::default();
        assert_eq!(splitter.push(b"a\xffb\n"), ["a\u{fffd}b"]);
        let mut tight = LineSplitter::new(4);
        assert!(tight.push(&[0x80; 13]).is_empty());
        assert_eq!(tight.push(b"\nok\n"), ["ok"]);
    }
}
