//! A transcript that is only in an account's Linux, read from there piece by piece: its newest
//! bytes first, older ones once a page or an item needs them, and what it gained since when its
//! newest page is asked for. Never the whole of it at once, and no more than [`MAX_HELD`].
//!
//! The pieces are held in a file without a name, which is gone with the [`History`]. What Linux
//! answers is not trusted: a piece that is not the one asked for is refused, and its bytes are
//! read as any transcript's are.
//!
//! [`History`]: super::History

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::time::{Duration, SystemTime};

use cm_chat_proto::is_session_id;
use serde::Deserialize;

use super::error::HistoryError;
use super::index::Index;
use super::lines::Bytes;
use super::storage::{Identity, Stat};

const SCRIPT: &str = include_str!("far.py");
/// The newest bytes read first: most often more than a page of items.
const FIRST: u64 = 4 * 1024 * 1024;
/// The most one question brings.
const MAX_PIECE: u64 = 16 * 1024 * 1024;
/// The most held of one record; what is older is left out, and said.
const MAX_HELD: u64 = 128 * 1024 * 1024;
/// How much of the end held is asked for again with what came after it, to be compared: Claude
/// Code may take its last lines back before it writes on.
const SEAM: u64 = 256;
const MAX_HEAD: usize = 4096;

/// Runs a program (its arguments) in the account's Linux, as its user, for at most so many
/// bytes of its output. It may block.
pub type Ask = Box<dyn FnMut(Vec<String>, usize) -> Result<Vec<u8>, FarError> + Send>;

/// Why a record in an account's Linux could not be read there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FarError {
    #[error("the account's Linux does not run")]
    NotRunning,
    #[error("the account's Linux did not answer")]
    NoAnswer,
    #[error("the account's Linux answered something else")]
    BadAnswer,
    #[error("the account's Linux has no such record")]
    NoRecord,
}

#[derive(Debug, Clone, Copy)]
enum Span {
    Newest(u64),
    /// The bytes from a place on, and how many.
    From(u64, u64),
}

struct Piece {
    identity: Identity,
    /// The whole record's.
    len: u64,
    modified: Option<SystemTime>,
    from: u64,
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
struct Head {
    bytes: Option<u64>,
    #[serde(default)]
    device: u64,
    #[serde(default)]
    inode: u64,
    #[serde(default)]
    modified: i64,
    #[serde(default)]
    from: u64,
    #[serde(default)]
    length: u64,
}

/// The arguments that ask for a piece, and what it may take.
fn question(session: &str, span: Span) -> (Vec<String>, usize) {
    let (from, length) = match span {
        Span::Newest(length) => (format!("-{length}"), length),
        Span::From(from, length) => (from.to_string(), length),
    };
    let argv = ["python3", "-I", "-c", SCRIPT, session, &from]
        .into_iter()
        .map(str::to_owned)
        .chain([length.to_string()])
        .collect();
    let most = usize::try_from(length).unwrap_or(usize::MAX);
    (argv, most.saturating_add(MAX_HEAD))
}

/// The piece `output` holds, when it is the one `span` asks for.
fn piece_of(mut output: Vec<u8>, span: Span) -> Result<Piece, FarError> {
    let cut = output
        .iter()
        .take(MAX_HEAD)
        .position(|byte| *byte == b'\n')
        .ok_or(FarError::BadAnswer)?;
    let head: Head = serde_json::from_slice(&output[..cut]).map_err(|_| FarError::BadAnswer)?;
    let len = head.bytes.ok_or(FarError::NoRecord)?;
    let bytes = output.split_off(cut + 1);
    let (from, length) = match span {
        Span::Newest(length) => (len.saturating_sub(length), length),
        Span::From(from, length) => (from.min(len), length),
    };
    let is_asked_for = head.from == from && head.length == length.min(len - from);
    if !is_asked_for || u64::try_from(bytes.len()) != Ok(head.length) {
        return Err(FarError::BadAnswer);
    }
    Ok(Piece {
        identity: Identity::in_linux(head.device, head.inode),
        len,
        modified: u64::try_from(head.modified)
            .ok()
            .and_then(|since| SystemTime::UNIX_EPOCH.checked_add(Duration::from_nanos(since))),
        from,
        bytes,
    })
}

/// Where a piece is in the file that holds them.
#[derive(Debug, Clone, Copy)]
struct Part {
    from: u64,
    len: u64,
    at: u64,
}

/// The pieces held, one after the other in the record, read as the record is.
#[derive(Debug)]
struct Held {
    file: File,
    /// In the record's order.
    parts: Vec<Part>,
    written: u64,
    place: u64,
}

impl Held {
    fn new() -> io::Result<Self> {
        Ok(Self {
            file: tempfile::tempfile()?,
            parts: Vec::new(),
            written: 0,
            place: 0,
        })
    }

    fn start(&self) -> u64 {
        self.parts.first().map_or(0, |part| part.from)
    }

    fn end(&self) -> u64 {
        self.parts.last().map_or(0, |part| part.from + part.len)
    }

    /// Whether `bytes` are what is held from `place` on.
    fn has(&mut self, place: u64, bytes: &[u8]) -> io::Result<bool> {
        let mut held = vec![0; bytes.len()];
        self.seek(SeekFrom::Start(place))?;
        self.read_exact(&mut held)?;
        Ok(held == bytes)
    }

    fn keep(&mut self, from: u64, bytes: &[u8]) -> io::Result<Part> {
        self.file.seek(SeekFrom::Start(self.written))?;
        self.file.write_all(bytes)?;
        let part = Part {
            from,
            len: bytes.len() as u64,
            at: self.written,
        };
        self.written += part.len;
        Ok(part)
    }
}

impl Read for Held {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let after = self.parts.partition_point(|part| part.from <= self.place);
        let Some(part) = after.checked_sub(1).and_then(|at| self.parts.get(at)) else {
            return Ok(0);
        };
        let into = self.place - part.from;
        let left = usize::try_from(part.len.saturating_sub(into)).unwrap_or(usize::MAX);
        let most = left.min(buffer.len());
        self.file.seek(SeekFrom::Start(part.at + into))?;
        let read = self.file.read(&mut buffer[..most])?;
        self.place += read as u64;
        Ok(read)
    }
}

impl Seek for Held {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let place = match to {
            SeekFrom::Start(place) => Some(place),
            SeekFrom::End(by) => self.end().checked_add_signed(by),
            SeekFrom::Current(by) => self.place.checked_add_signed(by),
        };
        self.place = place.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.place)
    }
}

/// One conversation's record in an account's Linux, and what of it is held here.
pub(crate) struct Far {
    session: String,
    ask: Ask,
    held: Held,
    identity: Identity,
    modified: Option<SystemTime>,
}

impl std::fmt::Debug for Far {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Far")
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

impl Far {
    /// The record of `session`, its newest bytes read.
    pub(crate) fn open(session: &str, ask: Ask) -> Result<Self, HistoryError> {
        if !is_session_id(session) {
            return Err(HistoryError::BadSession);
        }
        let mut far = Self {
            session: session.to_owned(),
            ask,
            held: Held::new().map_err(HistoryError::Read)?,
            identity: Identity::in_linux(0, 0),
            modified: None,
        };
        far.begin()?;
        Ok(far)
    }

    /// The index of what is held.
    pub(crate) fn index(&mut self) -> Result<Index, HistoryError> {
        let (stat, start) = (self.stat(), self.held.start());
        Index::build(&mut self.held, &stat, start).map_err(HistoryError::Read)
    }

    /// What was held when `index` was made is still all that is, but for what was added.
    pub(crate) fn is_followed_by(&mut self, index: &mut Index) -> Result<bool, HistoryError> {
        let stat = self.stat();
        if index.start != self.held.start() {
            return Ok(false);
        }
        index
            .follow(&mut self.held, &stat)
            .map_err(HistoryError::Read)
    }

    pub(crate) fn bytes(&mut self) -> &mut dyn Bytes {
        &mut self.held
    }

    pub(crate) fn start(&self) -> u64 {
        self.held.start()
    }

    /// Whether older bytes than those held may be asked for.
    pub(crate) fn can_grow(&self) -> bool {
        let start = self.held.start();
        start > 0 && self.held.end() - start < MAX_HELD
    }

    /// Asks for older bytes, as many as are held within bounds.
    pub(crate) fn grow(&mut self) -> Result<(), HistoryError> {
        let (start, end) = (self.held.start(), self.held.end());
        let from = start.saturating_sub((end - start).clamp(FIRST, MAX_PIECE));
        let piece = self.fetch(Span::From(from, start - from))?;
        if piece.identity != self.identity || piece.len < end {
            return self.begin();
        }
        let part = self
            .held
            .keep(from, &piece.bytes)
            .map_err(HistoryError::Read)?;
        self.held.parts.insert(0, part);
        Ok(())
    }

    /// Asks for what the record gained. False when it was begun anew: one put in its place, cut
    /// short, written over at its end, or grown by more than a piece.
    pub(crate) fn catch_up(&mut self) -> Result<bool, HistoryError> {
        let end = self.held.end();
        let seam = end.saturating_sub(SEAM).max(self.held.start());
        let known = usize::try_from(end - seam).unwrap_or(usize::MAX);
        let piece = self.fetch(Span::From(seam, MAX_PIECE))?;
        let is_whole =
            piece.identity == self.identity && piece.len >= end && piece.len - seam <= MAX_PIECE;
        let still_stands = is_whole
            && self
                .held
                .has(seam, &piece.bytes[..known])
                .map_err(HistoryError::Read)?;
        if !still_stands {
            self.begin()?;
            return Ok(false);
        }
        self.modified = piece.modified;
        let gained = &piece.bytes[known..];
        if !gained.is_empty() {
            let part = self.held.keep(end, gained).map_err(HistoryError::Read)?;
            self.held.parts.push(part);
        }
        Ok(true)
    }

    fn begin(&mut self) -> Result<(), HistoryError> {
        let piece = self.fetch(Span::Newest(FIRST))?;
        let mut held = Held::new().map_err(HistoryError::Read)?;
        let part = held
            .keep(piece.from, &piece.bytes)
            .map_err(HistoryError::Read)?;
        held.parts.push(part);
        self.held = held;
        self.identity = piece.identity;
        self.modified = piece.modified;
        Ok(())
    }

    fn fetch(&mut self, span: Span) -> Result<Piece, HistoryError> {
        let (argv, limit) = question(&self.session, span);
        let output = (self.ask)(argv, limit).map_err(HistoryError::Far)?;
        piece_of(output, span).map_err(HistoryError::Far)
    }

    /// Of what is held, not of what the record gained since.
    fn stat(&self) -> Stat {
        Stat {
            identity: self.identity,
            len: self.held.end(),
            modified: self.modified,
            created: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(bytes: u64, from: u64, length: u64) -> String {
        format!(
            "{{\"device\":1,\"inode\":2,\"bytes\":{bytes},\"modified\":3,\"from\":{from},\"length\":{length}}}\n"
        )
    }

    fn answered(head: &str, bytes: &[u8]) -> Vec<u8> {
        [head.as_bytes(), bytes].concat()
    }

    #[test]
    fn only_the_piece_asked_for_is_taken() {
        let piece = piece_of(answered(&head(10, 7, 3), b"abc"), Span::Newest(3)).unwrap();
        assert_eq!((piece.from, piece.len), (7, 10));
        assert_eq!(piece.bytes, b"abc");
        // A record shorter than asked for comes whole; one read past its end brings nothing.
        assert!(piece_of(answered(&head(2, 0, 2), b"ab"), Span::Newest(9)).is_ok());
        assert!(piece_of(answered(&head(2, 2, 0), b""), Span::From(5, 9)).is_ok());
        for (output, span) in [
            (answered(&head(10, 6, 3), b"abc"), Span::Newest(3)),
            (answered(&head(10, 7, 3), b"ab"), Span::Newest(3)),
            (answered(&head(10, 7, 3), b"abcd"), Span::Newest(3)),
            (answered(&head(10, 7, 2), b"ab"), Span::Newest(3)),
            (answered(&head(u64::MAX, 7, 3), b"abc"), Span::Newest(3)),
            (answered(&head(10, 4, 3), b"abc"), Span::From(5, 3)),
            (answered("not json\n", b""), Span::Newest(3)),
            (answered("{\"bytes\":-1}\n", b""), Span::Newest(3)),
            (vec![b'x'; 2 * MAX_HEAD], Span::Newest(3)),
            (Vec::new(), Span::Newest(3)),
        ] {
            assert!(matches!(piece_of(output, span), Err(FarError::BadAnswer)));
        }
        assert!(matches!(
            piece_of(b"{\"bytes\": null}\n".to_vec(), Span::Newest(3)),
            Err(FarError::NoRecord)
        ));
    }

    #[test]
    fn pieces_read_as_one_wherever_they_were_put() {
        let mut held = Held::new().unwrap();
        let newest = held.keep(6, b"ghi").unwrap();
        held.parts.push(newest);
        let older = held.keep(2, b"cdef").unwrap();
        held.parts.insert(0, older);
        let added = held.keep(9, b"j").unwrap();
        held.parts.push(added);
        assert_eq!((held.start(), held.end()), (2, 10));
        let mut whole = String::new();
        held.seek(SeekFrom::Start(2)).unwrap();
        held.read_to_string(&mut whole).unwrap();
        assert_eq!(whole, "cdefghij");
        held.seek(SeekFrom::Start(5)).unwrap();
        let mut across = [0_u8; 3];
        held.read_exact(&mut across).unwrap();
        assert_eq!(&across, b"fgh");
        // Before what is held, and after it, there is nothing.
        for place in [0, 10, 99] {
            held.seek(SeekFrom::Start(place)).unwrap();
            assert_eq!(held.read(&mut across).unwrap(), 0, "{place}");
        }
    }
}
