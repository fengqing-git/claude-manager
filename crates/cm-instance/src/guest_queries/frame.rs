//! The query helper's wire format (`helper.py`). Every header is one line of ASCII words,
//! followed by raw bytes:
//!
//! - first `sources <conversation> <list>` and the two scripts;
//! - a request: `<id> <query> <limit> <size>` and `size` bytes for the script's stdin;
//! - a reply: `<id> <code> <cut> <stdout> <stderr>` and both streams, each cut at the request's
//!   limit the way `cm_guest::RunOpts::max_output` cuts a command's.
//!
//! Replies come from Linux, so each one is checked before it is believed: a header longer than
//! any the helper writes, a word that is not a plain number, a reply to no open request or one
//! longer than its request allows is [`Malformed`], and the helper is not asked again.

use bytes::Bytes;
use cm_guest::{ExitStatus, Output};

/// Longer than any reply header the helper writes.
const MAX_HEADER: usize = 128;
/// Digits of the largest `u64`.
const MAX_DIGITS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Query {
    /// `conversation.py open`: the conversations live Claude Code processes registered.
    Open,
    /// `list.py`: the transcripts on Linux's own disk.
    List,
}

impl Query {
    fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::List => "list",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Malformed {
    #[error("a reply header longer than any the helper writes")]
    LongHeader,
    #[error("a reply header that is not five plain numbers")]
    Header,
    #[error("a reply to no open request")]
    UnknownRequest,
    #[error("a reply longer than its request allows")]
    Oversized,
}

/// The two scripts the helper runs, sent once as it starts.
pub(crate) fn sources(conversation: &str, list: &str) -> Bytes {
    let mut frame = format!("sources {} {}\n", conversation.len(), list.len()).into_bytes();
    frame.extend_from_slice(conversation.as_bytes());
    frame.extend_from_slice(list.as_bytes());
    Bytes::from(frame)
}

/// Request `id`: run `query` with `input` on its stdin, keeping `limit` bytes of each stream.
pub(crate) fn request(id: u64, query: Query, limit: usize, input: &[u8]) -> Bytes {
    let mut frame = format!("{id} {} {limit} {}\n", query.word(), input.len()).into_bytes();
    frame.extend_from_slice(input);
    Bytes::from(frame)
}

/// The helper's answer to request `id`, shaped like the one-shot command's output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reply {
    pub(crate) id: u64,
    pub(crate) output: Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Header {
    id: u64,
    code: u32,
    is_truncated: bool,
    stdout: usize,
    stderr: usize,
}

/// Splits the helper's stdout into replies as it arrives in chunks.
#[derive(Debug, Default)]
pub(crate) struct ReplyReader {
    buffer: Vec<u8>,
    header: Option<Header>,
}

impl ReplyReader {
    pub(crate) fn push(&mut self, data: &[u8]) {
        self.buffer.extend_from_slice(data);
    }

    /// The next whole reply, if one has arrived. `limit_of` gives the limit of an open request
    /// and `None` for any other id. Until it returns `None`, the buffer holds at most one
    /// header and the streams it announced, which its request bounds.
    pub(crate) fn next(
        &mut self,
        limit_of: impl FnOnce(u64) -> Option<usize>,
    ) -> Result<Option<Reply>, Malformed> {
        let header = match self.header {
            Some(header) => header,
            None => {
                let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') else {
                    if self.buffer.len() >= MAX_HEADER {
                        return Err(Malformed::LongHeader);
                    }
                    return Ok(None);
                };
                if end >= MAX_HEADER {
                    return Err(Malformed::LongHeader);
                }
                let header = parse_header(&self.buffer[..end]).ok_or(Malformed::Header)?;
                let limit = limit_of(header.id).ok_or(Malformed::UnknownRequest)?;
                if header.stdout > limit || header.stderr > limit {
                    return Err(Malformed::Oversized);
                }
                self.buffer.drain(..=end);
                self.header = Some(header);
                header
            }
        };
        if self.buffer.len() < header.stdout + header.stderr {
            return Ok(None);
        }
        let stdout: Vec<u8> = self.buffer.drain(..header.stdout).collect();
        let stderr: Vec<u8> = self.buffer.drain(..header.stderr).collect();
        self.header = None;
        Ok(Some(Reply {
            id: header.id,
            output: Output {
                status: ExitStatus::Code(header.code),
                stdout,
                stderr,
                truncated: header.is_truncated,
            },
        }))
    }
}

fn parse_header(line: &[u8]) -> Option<Header> {
    let mut words = line.split(|byte| *byte == b' ');
    let mut next = || number(words.next()?);
    let header = Header {
        id: next()?,
        code: u32::try_from(next()?).ok().filter(|code| *code <= 255)?,
        is_truncated: match next()? {
            0 => false,
            1 => true,
            _ => return None,
        },
        stdout: usize::try_from(next()?).ok()?,
        stderr: usize::try_from(next()?).ok()?,
    };
    words.next().is_none().then_some(header)
}

/// Only plain digits: `u64::from_str` would also take a sign.
fn number(word: &[u8]) -> Option<u64> {
    let is_plain = (1..=MAX_DIGITS).contains(&word.len()) && word.iter().all(u8::is_ascii_digit);
    is_plain.then(|| std::str::from_utf8(word).ok()?.parse().ok())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(id: u64, code: u32, cut: bool, stdout: &[u8], stderr: &[u8]) -> Vec<u8> {
        let mut frame = format!(
            "{id} {code} {} {} {}\n",
            u8::from(cut),
            stdout.len(),
            stderr.len()
        )
        .into_bytes();
        frame.extend_from_slice(stdout);
        frame.extend_from_slice(stderr);
        frame
    }

    fn any_request(_: u64) -> Option<usize> {
        Some(64)
    }

    #[test]
    fn frames_requests_and_sources_with_their_lengths() {
        assert_eq!(
            &request(7, Query::List, 8 << 20, b"a 1 2\n")[..],
            b"7 list 8388608 6\na 1 2\n"
        );
        assert_eq!(
            &request(1, Query::Open, 65536, b"")[..],
            b"1 open 65536 0\n"
        );
        assert_eq!(&sources("ab", "cde")[..], b"sources 2 3\nabcde");
    }

    #[test]
    fn reads_replies_however_they_are_split() {
        let mut stream = reply(2, 0, false, b"{\"pid\":1}\n", b"");
        stream.extend(reply(1, 1, true, b"", b"cannot tell\n"));
        let mut reader = ReplyReader::default();
        let mut replies = Vec::new();
        for byte in &stream {
            reader.push(std::slice::from_ref(byte));
            while let Some(reply) = reader.next(any_request).unwrap() {
                replies.push(reply);
            }
        }
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0].id, 2);
        assert_eq!(replies[0].output.stdout, b"{\"pid\":1}\n");
        assert!(replies[0].output.status.is_success());
        assert!(!replies[0].output.truncated);
        assert_eq!(replies[1].id, 1);
        assert_eq!(replies[1].output.status, ExitStatus::Code(1));
        assert_eq!(replies[1].output.stderr, b"cannot tell\n");
        assert!(replies[1].output.truncated);
        assert!(reader.buffer.is_empty());
    }

    #[test]
    fn rejects_headers_that_are_not_plain_numbers() {
        for header in [
            "1 0 0 0\n",
            "1 0 0 0 0 0\n",
            "+1 0 0 0 0\n",
            "1 -0 0 0 0\n",
            "1 256 0 0 0\n",
            "1 0 2 0 0\n",
            "1 0 0 x 0\n",
            "1  0 0 0 0\n",
            "1 0 0 0 0 \n",
            "1\t0 0 0 0\n",
            "1 0 0 0 0\r\n",
            "123456789012345678901 0 0 0 0\n",
            "\n",
        ] {
            let mut reader = ReplyReader::default();
            reader.push(header.as_bytes());
            assert_eq!(
                reader.next(any_request),
                Err(Malformed::Header),
                "{header:?}"
            );
        }
    }

    #[test]
    fn rejects_a_header_longer_than_the_helper_writes() {
        let mut reader = ReplyReader::default();
        reader.push(&[b'1'; MAX_HEADER]);
        assert_eq!(reader.next(any_request), Err(Malformed::LongHeader));
        let mut reader = ReplyReader::default();
        reader.push(format!("1 0 0 0 {}\n", "0".repeat(MAX_HEADER)).as_bytes());
        assert_eq!(reader.next(any_request), Err(Malformed::LongHeader));
    }

    #[test]
    fn believes_only_replies_to_open_requests_within_their_limit() {
        let open = |id| (id == 3).then_some(10);
        let mut reader = ReplyReader::default();
        reader.push(&reply(4, 0, false, b"", b""));
        assert_eq!(reader.next(open), Err(Malformed::UnknownRequest));
        for (stdout, stderr) in [(&[0_u8; 11][..], &[][..]), (&[][..], &[0_u8; 11][..])] {
            let mut reader = ReplyReader::default();
            reader.push(&reply(3, 0, false, stdout, stderr));
            assert_eq!(reader.next(open), Err(Malformed::Oversized));
        }
        let mut reader = ReplyReader::default();
        reader.push(&reply(3, 0, false, &[b'x'; 10], &[b'y'; 10]));
        assert_eq!(
            reader.next(open).unwrap().unwrap().output.stdout,
            [b'x'; 10]
        );
    }

    #[test]
    fn waits_for_the_streams_a_header_announced() {
        let mut reader = ReplyReader::default();
        reader.push(b"5 0 0 4 0\nab");
        assert_eq!(reader.next(any_request), Ok(None));
        // The header was taken: its id is not asked for again.
        reader.push(b"cd");
        let reply = reader.next(|_| None).unwrap().unwrap();
        assert_eq!(reply.output.stdout, b"abcd");
    }
}
