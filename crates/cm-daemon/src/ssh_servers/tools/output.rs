//! Remote output as Claude reads it: capped with its head and tail kept, and a job's recent
//! output kept in a bounded window with absolute offsets.

use std::collections::VecDeque;

/// Characters of each stream `run` returns.
pub(super) const MAX_CHARS: usize = 30_000;
/// Bytes kept per stream while a command runs: enough for [`MAX_CHARS`] characters of any
/// width at each end.
const KEPT_BYTES: usize = MAX_CHARS * 4;

/// The first and last bytes of a stream, and how many fell between them.
#[derive(Debug, Default)]
pub(super) struct HeadTail {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    omitted: u64,
}

impl HeadTail {
    pub(super) fn push(&mut self, mut bytes: &[u8]) {
        let half = KEPT_BYTES / 2;
        if self.head.len() < half {
            let taken = bytes.len().min(half - self.head.len());
            self.head.extend_from_slice(&bytes[..taken]);
            bytes = &bytes[taken..];
        }
        self.tail.extend(bytes);
        if self.tail.len() > half {
            let excess = self.tail.len() - half;
            self.tail.drain(..excess);
            self.omitted += excess as u64;
        }
    }

    /// At most [`MAX_CHARS`] characters, with a note where the middle was left out.
    pub(super) fn text(&self) -> String {
        let head = String::from_utf8_lossy(&self.head);
        let tail: Vec<u8> = self.tail.iter().copied().collect();
        let tail = String::from_utf8_lossy(&tail);
        let (head_count, tail_count) = (head.chars().count(), tail.chars().count());
        if self.omitted == 0 && head_count + tail_count <= MAX_CHARS {
            return format!("{head}{tail}");
        }
        let half = MAX_CHARS / 2;
        let kept_head: String = head.chars().take(half).collect();
        let kept_tail: String = tail.chars().skip(tail_count.saturating_sub(half)).collect();
        let dropped_chars = head_count.saturating_sub(half) + tail_count.saturating_sub(half);
        let note = if self.omitted > 0 {
            format!(
                "\n[… {} bytes and {dropped_chars} more characters omitted …]\n",
                self.omitted
            )
        } else {
            format!("\n[… {dropped_chars} characters omitted …]\n")
        };
        format!("{kept_head}{note}{kept_tail}")
    }
}

/// The last `capacity` bytes of a job's output, addressed by their offset from its start.
#[derive(Debug)]
pub(super) struct Window {
    data: VecDeque<u8>,
    /// Offset of `data[0]`.
    start: u64,
    capacity: usize,
}

/// What one read returns.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Slice {
    pub(super) text: String,
    /// Where the text begins; later than asked when that part was dropped.
    pub(super) offset: u64,
    /// Where to read next.
    pub(super) next: u64,
    /// Bytes before `offset` that were asked for but are gone.
    pub(super) dropped: u64,
}

impl Window {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            data: VecDeque::new(),
            start: 0,
            capacity,
        }
    }

    pub(super) fn push(&mut self, bytes: &[u8]) {
        self.data.extend(bytes);
        if self.data.len() > self.capacity {
            let excess = self.data.len() - self.capacity;
            self.data.drain(..excess);
            self.start += excess as u64;
        }
    }

    /// Offset just past the last byte.
    pub(super) fn end(&self) -> u64 {
        self.start + self.data.len() as u64
    }

    /// Up to `max_bytes` from `offset`, cut at a character boundary.
    pub(super) fn read(&self, offset: u64, max_bytes: usize) -> Slice {
        let from = offset.clamp(self.start, self.end());
        let dropped = from.saturating_sub(offset);
        let index = usize::try_from(from - self.start).unwrap_or(usize::MAX);
        let available = self.data.len().saturating_sub(index);
        let wanted = available.min(max_bytes);
        let mut bytes: Vec<u8> = self.data.range(index..index + wanted).copied().collect();
        if wanted < available {
            // Leave a character cut in two for the next read.
            let keep = complete_prefix(&bytes);
            bytes.truncate(keep);
        }
        let next = from + bytes.len() as u64;
        Slice {
            text: String::from_utf8_lossy(&bytes).into_owned(),
            offset: from,
            next,
            dropped,
        }
    }
}

/// The length of `bytes` without a UTF-8 sequence cut off at its end.
fn complete_prefix(bytes: &[u8]) -> usize {
    match std::str::from_utf8(bytes) {
        Ok(_) => bytes.len(),
        Err(error) if error.error_len().is_none() => error.valid_up_to(),
        Err(_) => {
            // Invalid bytes in the middle are shown as such; only a cut sequence at the very
            // end is held back.
            let tail_start = bytes.len().saturating_sub(3);
            (tail_start..bytes.len())
                .find(|start| {
                    let byte = bytes[*start];
                    byte >= 0xC0 && std::str::from_utf8(&bytes[*start..]).is_err()
                })
                .unwrap_or(bytes.len())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_output_comes_back_whole() {
        let mut output = HeadTail::default();
        output.push(b"hello ");
        output.push(b"world");
        assert_eq!(output.text(), "hello world");
        assert_eq!(HeadTail::default().text(), "");
    }

    #[test]
    fn long_output_keeps_its_head_and_tail_and_says_what_is_missing() {
        let mut output = HeadTail::default();
        output.push(b"START");
        for _ in 0..1000 {
            output.push(&[b'x'; 1000]);
        }
        output.push(b"END");
        let text = output.text();
        assert!(text.starts_with("START"));
        assert!(text.ends_with("END"));
        assert!(text.contains("bytes and"));
        assert!(text.chars().count() <= MAX_CHARS + 100);
        let mut wide = HeadTail::default();
        wide.push("é".repeat(40_000).as_bytes());
        assert!(wide.text().contains("characters omitted"));
        assert!(wide.text().chars().count() <= MAX_CHARS + 100);
    }

    #[test]
    fn a_window_keeps_the_latest_bytes_and_their_offsets() {
        let mut window = Window::new(10);
        window.push(b"0123456789");
        window.push(b"abcde");
        assert_eq!(window.end(), 15);
        let slice = window.read(0, 100);
        assert_eq!(slice.text, "56789abcde");
        assert_eq!((slice.offset, slice.next, slice.dropped), (5, 15, 5));
        let slice = window.read(12, 2);
        assert_eq!(
            (slice.text.as_str(), slice.next, slice.dropped),
            ("cd", 14, 0)
        );
        let slice = window.read(99, 10);
        assert_eq!(
            (slice.text.as_str(), slice.offset, slice.next),
            ("", 15, 15)
        );
    }

    #[test]
    fn reads_never_split_a_character() {
        let mut window = Window::new(100);
        window.push("aé".as_bytes());
        let slice = window.read(0, 2);
        assert_eq!(slice.text, "a");
        assert_eq!(slice.next, 1);
        let slice = window.read(slice.next, 2);
        assert_eq!(slice.text, "é");
    }
}
