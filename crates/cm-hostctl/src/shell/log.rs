//! A background job's output: the most recent bytes, addressed by absolute offsets so a reader
//! can continue where it stopped and see what it missed.

use std::collections::VecDeque;

/// Output kept per job.
pub(crate) const CAPACITY: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub(crate) struct OutputLog {
    data: VecDeque<u8>,
    /// Offset of `data[0]` in everything the job wrote.
    start: u64,
    capacity: usize,
}

impl Default for OutputLog {
    fn default() -> Self {
        Self::with_capacity(CAPACITY)
    }
}

/// Text read from a log.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Chunk {
    pub(crate) text: String,
    /// Where the next read continues.
    pub(crate) next: u64,
    /// Bytes between the requested offset and the oldest kept byte.
    pub(crate) skipped: u64,
}

impl OutputLog {
    pub(crate) fn with_capacity(capacity: usize) -> Self {
        Self {
            data: VecDeque::new(),
            start: 0,
            capacity,
        }
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) {
        self.data.extend(bytes);
        let excess = self.data.len().saturating_sub(self.capacity);
        if excess > 0 {
            self.data.drain(..excess);
            self.start += excess as u64;
        }
    }

    pub(crate) fn end(&self) -> u64 {
        self.start + self.data.len() as u64
    }

    /// The last `max_bytes` written, from a whole character on.
    pub(crate) fn tail(&self, max_bytes: usize) -> String {
        let begin = self.data.len().saturating_sub(max_bytes);
        let bytes: Vec<u8> = self.data.range(begin..).copied().collect();
        let skipped = if begin == 0 {
            0
        } else {
            bytes
                .iter()
                .take(3)
                .take_while(|byte| (**byte & 0xC0) == 0x80)
                .count()
        };
        String::from_utf8_lossy(&bytes[skipped..]).into_owned()
    }

    /// Up to `max_bytes` from `offset`, cut back to whole UTF-8 characters.
    pub(crate) fn read(&self, offset: u64, max_bytes: usize) -> Chunk {
        let from = offset.max(self.start).min(self.end());
        let skipped = from - offset.min(from);
        let begin = (from - self.start) as usize;
        let take = (self.data.len() - begin).min(max_bytes);
        let bytes: Vec<u8> = self.data.range(begin..begin + take).copied().collect();
        let (text, used) = decode_whole(&bytes, begin + take < self.data.len());
        Chunk {
            text,
            next: from + used as u64,
            skipped,
        }
    }
}

/// Decodes `bytes`; when more follows, an incomplete character at the end is left for the
/// next read. Returns the text and how many bytes it used.
pub(crate) fn decode_whole(bytes: &[u8], has_more: bool) -> (String, usize) {
    match std::str::from_utf8(bytes) {
        Ok(text) => (text.to_owned(), bytes.len()),
        Err(error) if error.error_len().is_none() && (has_more || bytes.len() < 4) => {
            let valid = error.valid_up_to();
            (String::from_utf8_lossy(&bytes[..valid]).into_owned(), valid)
        }
        Err(_) => (String::from_utf8_lossy(bytes).into_owned(), bytes.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_where_the_last_read_stopped() {
        let mut log = OutputLog::default();
        log.push(b"one ");
        let first = log.read(0, 100);
        assert_eq!(first.text, "one ");
        log.push(b"two");
        let second = log.read(first.next, 100);
        assert_eq!(second.text, "two");
        assert_eq!(second.next, 7);
        assert_eq!(log.read(second.next, 100).text, "");
    }

    #[test]
    fn says_how_much_was_dropped_from_the_front() {
        let mut log = OutputLog::with_capacity(4);
        log.push(b"abcdefgh");
        let chunk = log.read(0, 100);
        assert_eq!(chunk.text, "efgh");
        assert_eq!(chunk.skipped, 4);
        assert_eq!(chunk.next, 8);
    }

    #[test]
    fn keeps_whole_characters_at_the_end() {
        let mut log = OutputLog::default();
        log.push("中文ab".as_bytes());
        assert_eq!(log.tail(100), "中文ab");
        assert_eq!(log.tail(4), "ab");
        assert_eq!(log.tail(5), "文ab");
    }

    #[test]
    fn never_splits_a_character_between_reads() {
        let mut log = OutputLog::default();
        log.push("中文".as_bytes());
        let first = log.read(0, 4);
        assert_eq!(first.text, "中");
        assert_eq!(first.next, 3);
        assert_eq!(log.read(first.next, 4).text, "文");
    }
}
