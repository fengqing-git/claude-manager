//! A transcript's records, one per line: streamed in a byte range, each line bounded, so no
//! line can take more memory than a record may.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Take};

/// A transcript's bytes, each at its place in the transcript.
pub(crate) trait Bytes: Read + Seek {}

impl<T: Read + Seek + ?Sized> Bytes for T {}

/// What one line was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineInfo {
    pub(crate) offset: u64,
    /// The bytes it takes, its line break included.
    pub(crate) len: u64,
    pub(crate) is_terminated: bool,
    /// As long as a record may be or longer: its bytes were not kept.
    pub(crate) is_too_long: bool,
}

pub(crate) struct Lines<R> {
    reader: BufReader<Take<R>>,
    at: u64,
    max: usize,
}

impl<R: Read + Seek> Lines<R> {
    /// The lines from `start` up to `end`; a line of `max` bytes or more is skipped over.
    pub(crate) fn new(mut file: R, start: u64, end: u64, max: usize) -> io::Result<Self> {
        file.seek(SeekFrom::Start(start))?;
        let range = file.take(end.saturating_sub(start));
        Ok(Self {
            reader: BufReader::with_capacity(64 * 1024, range),
            at: start,
            max,
        })
    }

    /// The next line, its bytes without the line break in `line`; `None` at the end.
    pub(crate) fn next_into(&mut self, line: &mut Vec<u8>) -> io::Result<Option<LineInfo>> {
        line.clear();
        let offset = self.at;
        let mut len = 0_u64;
        let mut is_too_long = false;
        let is_terminated = loop {
            let buffer = self.reader.fill_buf()?;
            if buffer.is_empty() {
                break false;
            }
            let (chunk, is_found) = match buffer.iter().position(|byte| *byte == b'\n') {
                Some(at) => (&buffer[..at], true),
                None => (buffer, false),
            };
            if !is_too_long {
                if line.len() + chunk.len() >= self.max {
                    is_too_long = true;
                    line.clear();
                    line.shrink_to(64 * 1024);
                } else {
                    line.extend_from_slice(chunk);
                }
            }
            let used = chunk.len() + usize::from(is_found);
            self.reader.consume(used);
            len += used as u64;
            if is_found {
                break true;
            }
        };
        if len == 0 {
            return Ok(None);
        }
        self.at += len;
        Ok(Some(LineInfo {
            offset,
            len,
            is_terminated,
            is_too_long,
        }))
    }
}

/// The record at `offset`, `len` bytes with its line break, without the line break.
pub(crate) fn read_at<R: Read + Seek + ?Sized>(
    file: &mut R,
    offset: u64,
    len: u64,
) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(len).read_to_end(&mut bytes)?;
    if u64::try_from(bytes.len()).ok() != Some(len) {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    Ok(bytes)
}

/// The byte at `offset`, if the file reaches it.
pub(crate) fn byte_at<R: Read + Seek + ?Sized>(
    file: &mut R,
    offset: u64,
) -> io::Result<Option<u8>> {
    file.seek(SeekFrom::Start(offset))?;
    let mut byte = [0_u8];
    Ok((file.read(&mut byte)? == 1).then_some(byte[0]))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn all(bytes: &[u8], max: usize) -> Vec<(LineInfo, Vec<u8>)> {
        let mut lines = Lines::new(Cursor::new(bytes), 0, bytes.len() as u64, max).unwrap();
        let mut found = Vec::new();
        let mut line = Vec::new();
        while let Some(info) = lines.next_into(&mut line).unwrap() {
            found.push((info, line.clone()));
        }
        found
    }

    #[test]
    fn a_line_as_long_as_a_record_may_be_is_skipped_over() {
        let found = all(b"abc\nabcd\nab", 4);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].1, b"abc");
        assert!(!found[0].0.is_too_long && found[0].0.is_terminated);
        assert!(found[1].0.is_too_long && found[1].1.is_empty());
        assert_eq!((found[1].0.offset, found[1].0.len), (4, 5));
        assert_eq!(found[2].1, b"ab");
        assert!(!found[2].0.is_terminated);
    }

    #[test]
    fn reads_one_record_where_it_is() {
        let mut file = Cursor::new(b"one\ntwo\n".to_vec());
        assert_eq!(read_at(&mut file, 4, 4).unwrap(), b"two");
        assert!(read_at(&mut file, 4, 9).is_err());
        assert_eq!(byte_at(&mut file, 3).unwrap(), Some(b'\n'));
        assert_eq!(byte_at(&mut file, 8).unwrap(), None);
    }
}
