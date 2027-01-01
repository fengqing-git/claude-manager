//! How the runner and the keeper of its conversation's program write to each other, a line at a
//! time (`guest/agy/wire.py`). A line that begins with `{` is the app's own; any other is one of
//! `agy acp`'s, on its way from it or to it, behind its number. Each side counts from 1, so that
//! after a break either can name the last one it has: none is lost, and none goes twice. A line
//! longer than the host's log keeps comes and goes in pieces.

use std::collections::VecDeque;

use bytes::{BufMut, Bytes, BytesMut};
use serde_json::{Value, json};

/// As in `wire.py`: with its number a piece stays below what the host's log keeps of a line.
const PIECE: usize = 960 * 1024;

#[derive(Debug, PartialEq)]
pub(super) enum Heard {
    /// The program's line of this number; null for one that nobody can read or keep.
    Line(u64, Value),
    /// The keeper's own word.
    Word(Value),
    /// Nothing yet, or nothing new.
    Nothing,
    /// One before it never came.
    Gap,
}

#[derive(Default)]
pub(super) struct Wire {
    /// The keeper's name for this run of the program; none before it said so.
    run: Option<String>,
    /// The last of the program's lines that was read, and of those the keeper knows of.
    read: u64,
    told: u64,
    /// What came so far of the line after it.
    pieces: BytesMut,
    /// The last line for the program.
    sent: u64,
    /// Those the keeper did not say it took, oldest first.
    untaken: VecDeque<(u64, Bytes)>,
}

impl Wire {
    pub(super) fn run(&self) -> Option<&str> {
        self.run.as_deref()
    }

    /// The last of the program's lines that was read.
    pub(super) fn read(&self) -> u64 {
        self.read
    }

    pub(super) fn hear(&mut self, line: &[u8]) -> Heard {
        if line.first() == Some(&b'{') {
            let word = serde_json::from_slice(line).ok();
            return word.map_or(Heard::Nothing, |word| self.hear_word(word));
        }
        let Some((number, has_more, piece)) = numbered(line) else {
            return Heard::Nothing;
        };
        if number <= self.read {
            return Heard::Nothing;
        }
        if number != self.read + 1 {
            return Heard::Gap;
        }
        if has_more {
            self.pieces.extend_from_slice(piece);
            return Heard::Nothing;
        }
        self.read = number;
        let whole = if self.pieces.is_empty() {
            serde_json::from_slice(piece)
        } else {
            self.pieces.extend_from_slice(piece);
            serde_json::from_slice(&std::mem::take(&mut self.pieces))
        };
        Heard::Line(number, whole.unwrap_or_default())
    }

    fn hear_word(&mut self, word: Value) -> Heard {
        let number = |field: &str| word.get(field).and_then(Value::as_u64);
        match word.get("type").and_then(Value::as_str) {
            Some("joined") => {
                self.run = word["run"].as_str().map(str::to_owned);
                // The line it was at is told once more, from its beginning.
                self.pieces.clear();
                self.taken(number("took").unwrap_or_default());
            }
            Some("took") => self.taken(number("n").unwrap_or_default()),
            Some("dropped") => {
                let number = number("n").unwrap_or_default();
                if number != self.read + 1 {
                    return if number <= self.read {
                        Heard::Nothing
                    } else {
                        Heard::Gap
                    };
                }
                self.read = number;
                return Heard::Line(number, Value::Null);
            }
            _ => {}
        }
        Heard::Word(word)
    }

    fn taken(&mut self, number: u64) {
        while self
            .untaken
            .front()
            .is_some_and(|(first, _)| *first <= number)
        {
            self.untaken.pop_front();
        }
    }

    /// `line` as it goes to the program, kept until the keeper has it.
    pub(super) fn give(&mut self, line: &Value) -> Bytes {
        self.sent += 1;
        let written = written(self.sent, line.to_string().as_bytes());
        self.untaken.push_back((self.sent, written.clone()));
        written
    }

    /// Whether the keeper did not say that it took the line of `number`.
    pub(super) fn is_untaken(&self, number: u64) -> bool {
        self.untaken.iter().any(|(one, _)| *one == number)
    }

    /// The number of the last line for the program.
    pub(super) fn sent(&self) -> u64 {
        self.sent
    }

    /// What the keeper is to be given over a way that just opened.
    pub(super) fn untaken(&self) -> impl Iterator<Item = Bytes> {
        self.untaken.iter().map(|(_, line)| line.clone())
    }

    /// Lets the keeper forget what was read since it was told so last.
    pub(super) fn acknowledge(&mut self) -> Option<Bytes> {
        (self.read > self.told).then(|| {
            self.told = self.read;
            word(&json!({ "type": "read", "n": self.read }))
        })
    }
}

/// A word of the app's own, for the keeper.
pub(super) fn word(word: &Value) -> Bytes {
    format!("{word}\n").into()
}

/// The number, whether more of the line follows, and what there is of it.
fn numbered(line: &[u8]) -> Option<(u64, bool, &[u8])> {
    let space = line.iter().position(|byte| *byte == b' ')?;
    let (head, piece) = (&line[..space], &line[space + 1..]);
    let digits = head.strip_suffix(b"+");
    let number = std::str::from_utf8(digits.unwrap_or(head)).ok()?;
    Some((number.parse().ok()?, digits.is_some(), piece))
}

fn written(number: u64, line: &[u8]) -> Bytes {
    let mut written = BytesMut::with_capacity(line.len() + 32);
    let mut pieces = line.chunks(PIECE).peekable();
    while let Some(piece) = pieces.next() {
        let more = if pieces.peek().is_some() { "+" } else { "" };
        written.put_slice(format!("{number}{more} ").as_bytes());
        written.put_slice(piece);
        written.put_u8(b'\n');
    }
    written.freeze()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(number: u64) -> Heard {
        Heard::Line(number, json!({ "id": number }))
    }

    fn said(number: u64) -> Vec<u8> {
        format!("{number} {}", json!({ "id": number })).into_bytes()
    }

    #[test]
    fn every_line_is_heard_once_whatever_is_told_again() {
        let mut wire = Wire::default();
        assert_eq!(wire.acknowledge(), None);
        assert_eq!(wire.hear(&said(1)), line(1));
        assert_eq!(wire.hear(&said(2)), line(2));
        assert_eq!(wire.hear(&said(1)), Heard::Nothing);
        assert_eq!(wire.hear(&said(4)), Heard::Gap);
        assert_eq!(wire.read(), 2);
        let read = wire.acknowledge().unwrap();
        assert_eq!(read, "{\"n\":2,\"type\":\"read\"}\n");
        assert_eq!(wire.acknowledge(), None, "said once");
        assert_eq!(wire.hear(&said(3)), line(3));
    }

    #[test]
    fn what_nobody_can_read_still_counts() {
        let mut wire = Wire::default();
        assert_eq!(wire.hear(b"1 half a l"), Heard::Line(1, Value::Null));
        assert_eq!(wire.hear(b"2 \xff\xfe"), Heard::Line(2, Value::Null));
        let dropped = br#"{"type":"dropped","n":3,"bytes":99000000}"#;
        assert_eq!(wire.hear(dropped), Heard::Line(3, Value::Null));
        assert_eq!(wire.hear(dropped), Heard::Nothing);
        assert_eq!(wire.hear(br#"{"type":"dropped","n":5}"#), Heard::Gap);
        assert_eq!(wire.hear(&said(4)), line(4));
        for odd in [&b""[..], b"Warning: something", b"x 1", b"{\"type\":"] {
            assert_eq!(wire.hear(odd), Heard::Nothing);
        }
    }

    #[test]
    fn a_long_line_goes_and_comes_in_pieces() {
        let long = json!({ "text": "ä".repeat(PIECE) });
        let written = Wire::default().give(&long);
        let lines: Vec<&[u8]> = written.split(|byte| *byte == b'\n').collect();
        let (nothing, pieces) = lines.split_last().unwrap();
        assert!(nothing.is_empty() && pieces.len() == 3);
        assert!(pieces.iter().all(|piece| piece.len() < 1024 * 1024));
        let mut wire = Wire::default();
        assert_eq!(wire.hear(pieces[0]), Heard::Nothing);
        // The way broke within it: it comes again from its beginning.
        let joined = br#"{"type":"joined","run":"r","took":0,"protocol":1}"#;
        assert!(matches!(wire.hear(joined), Heard::Word(_)));
        assert_eq!(wire.hear(pieces[0]), Heard::Nothing);
        assert_eq!(wire.hear(pieces[1]), Heard::Nothing);
        assert_eq!(wire.hear(pieces[2]), Heard::Line(1, long));
    }

    #[test]
    fn what_the_keeper_did_not_take_goes_again_and_nothing_else() {
        let mut wire = Wire::default();
        let lines: Vec<Bytes> = (1..=3).map(|id| wire.give(&json!({ "id": id }))).collect();
        assert_eq!(lines[0], "1 {\"id\":1}\n");
        assert!(wire.run().is_none() && wire.untaken().eq(lines.iter().cloned()));
        let joined =
            |took: u64| format!(r#"{{"type":"joined","run":"r1","took":{took},"protocol":1}}"#);
        assert!(matches!(wire.hear(joined(0).as_bytes()), Heard::Word(_)));
        assert_eq!(wire.run(), Some("r1"));
        wire.hear(br#"{"type":"took","n":1}"#);
        assert_eq!(wire.untaken().count(), 2);
        wire.hear(joined(2).as_bytes());
        assert!(wire.untaken().eq(lines.iter().skip(2).cloned()));
        wire.hear(br#"{"type":"took","n":3}"#);
        assert_eq!(wire.untaken().count(), 0);
        assert_eq!(wire.give(&json!({})), "4 {}\n");
    }
}
