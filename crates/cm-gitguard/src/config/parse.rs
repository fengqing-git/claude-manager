//! Git's configuration syntax, read the way git's own reader (`config.c`) reads it, including
//! its corner cases: CR LF line ends, a UTF-8 byte order mark, a variable on the same line as
//! its section header, and names and values that end at the first NUL byte (git hands them
//! on as C strings). Each entry remembers where it sits so it can be taken out in place.

use std::ops::Range;

/// One `name = value` line (or several, joined by backslashes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The full name as git stores it: section and variable lowercased, a quoted subsection
    /// as written; cut at the first NUL byte.
    pub(crate) name: Vec<u8>,
    /// `None` for a variable without `=`, which git reads as true. Cut at the first NUL byte.
    pub(crate) value: Option<Vec<u8>>,
    /// From the first letter of the variable to the end of the value, before the line end.
    pub(crate) text: Range<usize>,
    /// What to delete to take the entry out: its whole lines when nothing else is on them,
    /// otherwise just `text`.
    pub(crate) removal: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("git cannot read line {line} of the configuration")]
pub(crate) struct ParseError {
    pub(crate) line: usize,
}

const BYTE_ORDER_MARK: &[u8] = b"\xEF\xBB\xBF";

/// Reads a whole configuration file. Fails exactly where git reports a bad config line.
pub(crate) fn parse(source: &[u8]) -> Result<Vec<Entry>, ParseError> {
    let mut reader = Reader::new(source);
    let marked = source
        .iter()
        .zip(BYTE_ORDER_MARK)
        .take_while(|(byte, mark)| byte == mark)
        .count();
    match marked {
        0 => {}
        3 => {
            reader.pos = 3;
            reader.line_start = 3;
        }
        // Git refuses a partial byte order mark.
        _ => return Err(reader.error()),
    }
    let mut entries = Vec::new();
    let mut name = Vec::new();
    let mut base_len = 0;
    let mut in_comment = false;
    loop {
        let c = reader.next();
        if c == b'\n' {
            if reader.is_eof {
                return Ok(entries);
            }
            in_comment = false;
            continue;
        }
        if in_comment || is_space(c) {
            continue;
        }
        if c == b'#' || c == b';' {
            in_comment = true;
            continue;
        }
        if c == b'[' {
            name.clear();
            if !reader.section(&mut name) || name.is_empty() {
                return Err(reader.error());
            }
            name.push(b'.');
            base_len = name.len();
            continue;
        }
        if !c.is_ascii_alphabetic() {
            return Err(reader.error());
        }
        name.truncate(base_len);
        name.push(c.to_ascii_lowercase());
        let entry = reader.entry(&mut name)?;
        entries.push(entry);
    }
}

/// Git's own `isspace`: no vertical tab or form feed.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

fn is_key_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'-'
}

/// The part before the first NUL byte, as git's C strings see it.
fn c_string(mut bytes: Vec<u8>) -> Vec<u8> {
    if let Some(nul) = bytes.iter().position(|&byte| byte == 0) {
        bytes.truncate(nul);
    }
    bytes
}

struct Reader<'a> {
    source: &'a [u8],
    pos: usize,
    /// Where the character returned last starts.
    last: usize,
    is_eof: bool,
    line: usize,
    line_start: usize,
}

impl<'a> Reader<'a> {
    fn new(source: &'a [u8]) -> Self {
        Self {
            source,
            pos: 0,
            last: 0,
            is_eof: false,
            line: 1,
            line_start: 0,
        }
    }

    fn error(&self) -> ParseError {
        ParseError { line: self.line }
    }

    /// Like git's `get_next_char`: CR LF reads as LF, and the end of the file as a newline.
    fn next(&mut self) -> u8 {
        self.last = self.pos;
        let Some(&byte) = self.source.get(self.pos) else {
            self.is_eof = true;
            return b'\n';
        };
        self.pos += 1;
        let mut c = byte;
        if c == b'\r' && self.source.get(self.pos) == Some(&b'\n') {
            self.pos += 1;
            c = b'\n';
        }
        if c == b'\n' {
            self.line += 1;
            self.line_start = self.pos;
        }
        c
    }

    /// `[section]`, `[section.sub]` (all lowercased), or `[section "sub"]`; after the `[`.
    fn section(&mut self, name: &mut Vec<u8>) -> bool {
        loop {
            let c = self.next();
            if self.is_eof {
                return false;
            }
            if c == b']' {
                return true;
            }
            if is_space(c) {
                return self.subsection(name, c);
            }
            if !is_key_char(c) && c != b'.' {
                return false;
            }
            name.push(c.to_ascii_lowercase());
        }
    }

    fn subsection(&mut self, name: &mut Vec<u8>, first: u8) -> bool {
        let mut c = first;
        loop {
            if c == b'\n' {
                return false;
            }
            c = self.next();
            if !is_space(c) {
                break;
            }
        }
        if c != b'"' {
            return false;
        }
        name.push(b'.');
        loop {
            let mut c = self.next();
            if c == b'\n' {
                return false;
            }
            if c == b'"' {
                break;
            }
            // A backslash keeps whatever follows it.
            if c == b'\\' {
                c = self.next();
                if c == b'\n' {
                    return false;
                }
            }
            name.push(c);
        }
        self.next() == b']'
    }

    /// The rest of a variable after its first letter, and its value.
    fn entry(&mut self, name: &mut Vec<u8>) -> Result<Entry, ParseError> {
        let start = self.last;
        let line_start = self.line_start;
        let mut c;
        loop {
            c = self.next();
            if self.is_eof || !is_key_char(c) {
                break;
            }
            name.push(c.to_ascii_lowercase());
        }
        while c == b' ' || c == b'\t' {
            c = self.next();
        }
        let value = if c == b'\n' {
            None
        } else if c == b'=' {
            Some(self.value().ok_or_else(|| self.error())?)
        } else {
            return Err(self.error());
        };
        // `last` is now the line end (or the end of the file) that closed the entry.
        let end = self.last;
        let after = self.pos;
        let is_alone = self.source[line_start..start]
            .iter()
            .all(|&byte| matches!(byte, b' ' | b'\t' | b'\r'));
        Ok(Entry {
            name: c_string(name.clone()),
            value: value.map(c_string),
            text: start..end,
            removal: if is_alone {
                line_start..after
            } else {
                start..end
            },
        })
    }

    /// Like git's `parse_value`; `None` where git reports an error.
    fn value(&mut self) -> Option<Vec<u8>> {
        let mut value = Vec::new();
        let mut is_quoted = false;
        let mut in_comment = false;
        let mut trim_len = 0;
        loop {
            let c = self.next();
            if c == b'\n' {
                if is_quoted {
                    return None;
                }
                if trim_len != 0 {
                    value.truncate(trim_len);
                }
                return Some(value);
            }
            if in_comment {
                continue;
            }
            if is_space(c) && !is_quoted {
                if trim_len == 0 {
                    trim_len = value.len();
                }
                if !value.is_empty() {
                    value.push(c);
                }
                continue;
            }
            if !is_quoted && (c == b';' || c == b'#') {
                in_comment = true;
                continue;
            }
            trim_len = 0;
            if c == b'\\' {
                let escaped = match self.next() {
                    // A backslash at the end of a line continues the value.
                    b'\n' => continue,
                    b't' => b'\t',
                    b'b' => 0x08,
                    b'n' => b'\n',
                    other @ (b'\\' | b'"') => other,
                    _ => return None,
                };
                value.push(escaped);
                continue;
            }
            if c == b'"' {
                is_quoted = !is_quoted;
                continue;
            }
            value.push(c);
        }
    }
}

/// A stored name split the way git looks names up: the section before the first dot, the
/// variable after the last one, and the subsection in between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NameParts<'a> {
    pub(crate) section: &'a [u8],
    pub(crate) subsection: Option<&'a [u8]>,
    pub(crate) variable: &'a [u8],
}

impl<'a> NameParts<'a> {
    /// `None` for names without a dot, which git never looks up.
    pub(crate) fn split(name: &'a [u8]) -> Option<Self> {
        let first = name.iter().position(|&byte| byte == b'.')?;
        let last = name.iter().rposition(|&byte| byte == b'.')?;
        Some(Self {
            section: &name[..first],
            subsection: (first != last).then(|| &name[first + 1..last]),
            variable: &name[last + 1..],
        })
    }
}
