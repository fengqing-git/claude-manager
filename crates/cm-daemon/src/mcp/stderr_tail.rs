//! The end of a program's stderr, kept only for Claude Manager's own built-in servers so a
//! failure in the log says why they stopped. What is shown is short and masked like a bug
//! report, since a stack trace can still carry paths or page addresses.

use std::collections::VecDeque;

use cm_model::redact::{self, Counts, Known, LOG_LINE_CHARS, Scrubber};

/// Bytes kept from the end of stderr.
const KEEP: usize = 2048;

#[derive(Default)]
pub(crate) struct StderrTail {
    bytes: VecDeque<u8>,
    is_cut: bool,
}

impl StderrTail {
    pub(crate) fn record(&mut self, chunk: &[u8]) {
        let kept = &chunk[chunk.len().saturating_sub(KEEP)..];
        let excess = (self.bytes.len() + kept.len()).saturating_sub(KEEP);
        self.is_cut |= kept.len() < chunk.len() || excess > 0;
        self.bytes.drain(..excess.min(self.bytes.len()));
        self.bytes.extend(kept);
    }

    /// One log-friendly line, or `None` when nothing was written.
    pub(crate) fn render(&self) -> Option<String> {
        let (front, back) = self.bytes.as_slices();
        let mut text: String = String::from_utf8_lossy(&[front, back].concat())
            .chars()
            .map(|character| match character {
                '\n' => '\n',
                character if character.is_control() => ' ',
                character => character,
            })
            .collect();
        // A line cut at the front is noise.
        if self.is_cut
            && let Some(end) = text.find('\n')
        {
            text.drain(..=end);
        }
        let known = Known {
            homes: cm_platform::user_home_dir()
                .map(|home| home.to_string_lossy().into_owned())
                .into_iter()
                .collect(),
            ..Known::default()
        };
        let masked = redact::text(
            &Scrubber::new(&known, LOG_LINE_CHARS),
            &text,
            &mut Counts::default(),
        );
        let lines: Vec<&str> = masked
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        (!lines.is_empty()).then(|| lines.join(" | "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_masked_end_on_one_line() {
        let mut tail = StderrTail::default();
        assert_eq!(tail.render(), None);
        tail.record(&vec![b'a'; 5000]);
        tail.record(b"\nError: boom\n\x1b[31m  at fail (token=abcdefgh123)\n");
        let rendered = tail.render().unwrap();
        assert!(!rendered.contains("abcdefgh123"), "{rendered}");
        assert!(
            rendered.starts_with("Error: boom | [31m  at fail (token="),
            "{rendered}"
        );
        assert!(!rendered.contains('\n') && !rendered.contains('\x1b'));
    }
}
