//! Keeping and showing command output without holding or returning unbounded amounts.

/// Bytes kept from each end of a stream.
const KEEP: usize = 64 * 1024;

/// The first and last [`KEEP`] bytes of a stream, and how much there was.
#[derive(Debug, Default)]
pub(crate) struct HeadTail {
    head: Vec<u8>,
    tail: Vec<u8>,
    total: u64,
}

impl HeadTail {
    pub(crate) fn push(&mut self, mut bytes: &[u8]) {
        self.total += bytes.len() as u64;
        if self.head.len() < KEEP {
            let take = bytes.len().min(KEEP - self.head.len());
            self.head.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
        }
        if bytes.is_empty() {
            return;
        }
        self.tail.extend_from_slice(bytes);
        if self.tail.len() > KEEP * 2 {
            self.tail.drain(..self.tail.len() - KEEP);
        }
    }

    /// The output as text of at most `max_chars` characters, keeping its start and end.
    pub(crate) fn render(&self, max_chars: usize) -> String {
        let tail_start = self.tail.len().saturating_sub(KEEP);
        let tail = &self.tail[tail_start..];
        let dropped = self.total - (self.head.len() + tail.len()) as u64;
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        if dropped > 0 {
            text.push_str(&format!("\n[… {dropped} bytes not kept …]\n"));
        }
        text.push_str(&String::from_utf8_lossy(tail));
        shorten(&text, max_chars)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.total == 0
    }
}

/// `text` cut to `max_chars` characters around the middle, saying how much was left out.
pub(crate) fn shorten(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        return text.to_owned();
    }
    let half = max_chars / 2;
    let head: String = text.chars().take(half).collect();
    let tail: String = text.chars().skip(count - half).collect();
    format!(
        "{head}\n[… {} characters omitted …]\n{tail}",
        count - half * 2
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_everything_that_fits() {
        let mut output = HeadTail::default();
        output.push(b"hello ");
        output.push(b"world");
        assert_eq!(output.render(100), "hello world");
        assert!(!output.is_empty());
    }

    #[test]
    fn keeps_both_ends_of_a_long_stream() {
        let mut output = HeadTail::default();
        output.push(b"START");
        for _ in 0..1000 {
            output.push(&[b'x'; 1024]);
        }
        output.push(b"END");
        let text = output.render(usize::MAX);
        assert!(text.starts_with("START"));
        assert!(text.ends_with("END"));
        assert!(text.contains("bytes not kept"));
        assert!(output.head.len() + output.tail.len() <= KEEP * 3);
    }

    #[test]
    fn shortens_by_characters_not_bytes() {
        let text = "中".repeat(100);
        let short = shorten(&text, 10);
        assert!(short.starts_with("中中中中中\n"));
        assert!(short.ends_with("\n中中中中中"));
        assert!(short.contains("90 characters omitted"));
    }
}
