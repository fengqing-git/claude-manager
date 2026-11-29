use bytes::Bytes;

pub(super) enum Part {
    Data(Bytes),
    Image(Bytes),
}

pub(super) struct Parser {
    pasted: bool,
    matched: usize,
    alt_image: bool,
    pending_escape: bool,
}

impl Default for Parser {
    fn default() -> Self {
        Self::new(cfg!(windows))
    }
}

impl Parser {
    pub(super) fn new(alt_image: bool) -> Self {
        Self {
            pasted: false,
            matched: 0,
            alt_image,
            pending_escape: false,
        }
    }

    pub(super) fn has_pending_escape(&self) -> bool {
        self.pending_escape
    }

    pub(super) fn flush(&mut self) -> Option<Bytes> {
        if !std::mem::take(&mut self.pending_escape) {
            return None;
        }
        self.matched = 1;
        Some(Bytes::from_static(b"\x1b"))
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut data = Vec::new();
        for &byte in bytes {
            if std::mem::take(&mut self.pending_escape) {
                if byte == b'v' {
                    if !data.is_empty() {
                        parts.push(Part::Data(Bytes::from(std::mem::take(&mut data))));
                    }
                    parts.push(Part::Image(Bytes::from_static(b"\x1bv")));
                    continue;
                }
                data.push(0x1b);
                self.matched = 1;
            }
            if self.alt_image && byte == 0x1b && !self.pasted && self.matched == 0 {
                self.pending_escape = true;
                continue;
            }
            if byte == 0x16 && !self.pasted && self.matched == 0 {
                if !data.is_empty() {
                    parts.push(Part::Data(Bytes::from(std::mem::take(&mut data))));
                }
                parts.push(Part::Image(Bytes::from_static(b"\x16")));
                continue;
            }
            data.push(byte);
            let marker = if self.pasted {
                b"\x1b[201~"
            } else {
                b"\x1b[200~"
            };
            if byte == marker[self.matched] {
                self.matched += 1;
                if self.matched == marker.len() {
                    self.pasted = !self.pasted;
                    self.matched = 0;
                }
            } else {
                self.matched = usize::from(byte == 0x1b);
            }
        }
        if !data.is_empty() {
            parts.push(Part::Data(Bytes::from(data)));
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(chunks: &[&[u8]]) -> (Vec<u8>, usize) {
        collect_with_alt(chunks, false)
    }

    fn collect_with_alt(chunks: &[&[u8]], alt_image: bool) -> (Vec<u8>, usize) {
        let mut parser = Parser::new(alt_image);
        let mut bytes = Vec::new();
        let mut images = 0;
        for chunk in chunks {
            for part in parser.push(chunk) {
                match part {
                    Part::Data(data) => bytes.extend_from_slice(&data),
                    Part::Image(_) => images += 1,
                }
            }
        }
        if let Some(pending) = parser.flush() {
            bytes.extend_from_slice(&pending);
        }
        (bytes, images)
    }

    #[test]
    fn preserves_bracketed_paste_at_every_chunk_boundary() {
        let input = b"before\x16\x1b[200~text\x16\r\x1b[201~\x16after";
        let expected = b"before\x1b[200~text\x16\r\x1b[201~after";
        for split in 0..=input.len() {
            assert_eq!(
                collect(&[&input[..split], &input[split..]]),
                (expected.to_vec(), 2)
            );
        }
        let chunks: Vec<_> = input.chunks(1).collect();
        assert_eq!(collect(&chunks), (expected.to_vec(), 2));
    }

    #[test]
    fn never_delays_escape_or_reinterprets_its_control_payload() {
        let mut parser = Parser::new(false);
        assert!(
            matches!(parser.push(b"\x1b").as_slice(), [Part::Data(bytes)] if bytes.as_ref() == b"\x1b")
        );
        assert!(
            matches!(parser.push(b"\x16").as_slice(), [Part::Data(bytes)] if bytes.as_ref() == b"\x16")
        );
        assert!(matches!(parser.push(b"\x16").as_slice(), [Part::Image(_)]));
    }

    #[test]
    fn preserves_invalid_escape_sequences_and_adjacent_image_requests() {
        assert_eq!(
            collect(&[b"\x1b[20x\x16\x16\x1b[201~"]),
            (b"\x1b[20x\x1b[201~".to_vec(), 2)
        );
    }

    #[test]
    fn windows_alt_v_survives_chunking_and_preserves_bracketed_text() {
        let input = b"before\x1bv\x1b[200~text\x1bv\x16\x1b[201~\x16after\x1b";
        let expected = b"before\x1b[200~text\x1bv\x16\x1b[201~after\x1b";
        for split in 0..=input.len() {
            assert_eq!(
                collect_with_alt(&[&input[..split], &input[split..]], true),
                (expected.to_vec(), 2)
            );
        }
        let chunks: Vec<_> = input.chunks(1).collect();
        assert_eq!(collect_with_alt(&chunks, true), (expected.to_vec(), 2));
        assert_eq!(collect(&[b"\x1bv"]), (b"\x1bv".to_vec(), 0));
    }

    #[test]
    fn a_flushed_escape_never_turns_a_later_v_into_a_clipboard_request() {
        let mut parser = Parser::new(true);
        assert!(parser.push(b"\x1b").is_empty());
        assert!(parser.has_pending_escape());
        assert_eq!(parser.flush(), Some(Bytes::from_static(b"\x1b")));
        assert!(!parser.has_pending_escape());
        assert!(
            matches!(parser.push(b"v").as_slice(), [Part::Data(data)] if data.as_ref() == b"v")
        );
    }
}
