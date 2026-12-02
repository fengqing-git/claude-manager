//! Output split into lines, each at most a limit long: a longer line (a large file in a tool
//! call) is skipped whole, so memory stays bounded whatever a program prints.

/// Longest line kept.
pub(crate) const MAX_LINE: usize = 4 * 1024 * 1024;

#[derive(Debug, Default)]
pub(crate) struct Lines {
    line: Vec<u8>,
    is_skipping: bool,
}

impl Lines {
    /// Calls `each` with every line `chunk` completes, without its line break.
    pub(crate) fn push(&mut self, chunk: &[u8], mut each: impl FnMut(&[u8])) {
        for part in chunk.split_inclusive(|byte| *byte == b'\n') {
            let (text, is_end) = match part.strip_suffix(b"\n") {
                Some(text) => (text, true),
                None => (part, false),
            };
            if !self.is_skipping {
                if self.line.len() + text.len() > MAX_LINE {
                    self.line = Vec::new();
                    self.is_skipping = true;
                } else {
                    self.line.extend_from_slice(text);
                }
            }
            if is_end {
                if !self.is_skipping {
                    let line = std::mem::take(&mut self.line);
                    each(&line);
                }
                self.is_skipping = false;
            }
        }
    }

    /// What came after the last line break, once nothing more will.
    pub(crate) fn take_rest(&mut self) -> Vec<u8> {
        let rest = std::mem::take(&mut self.line);
        if std::mem::take(&mut self.is_skipping) {
            return Vec::new();
        }
        rest
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.line.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_may_arrive_in_pieces_and_oversized_ones_are_skipped() {
        let mut lines = Lines::default();
        let mut seen = Vec::new();
        lines.push(b"one\ntw", |line| seen.push(line.to_vec()));
        lines.push(b"o\n", |line| seen.push(line.to_vec()));
        lines.push(&vec![b'x'; MAX_LINE + 1], |line| seen.push(line.to_vec()));
        lines.push(b"x\nthree\n", |line| seen.push(line.to_vec()));
        assert_eq!(seen, [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]);
        assert!(lines.capacity() <= MAX_LINE * 2);
    }
}
