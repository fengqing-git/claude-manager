//! What a conversation list needs from one Claude Code transcript, read the way the guest's
//! `history.py` reads it: where and when it started and what it opened with from the head,
//! Claude Code's own titles from the tail, and how it ran from both. The record that goes past
//! the head is read whole, up to [`MAX_RECORD`]: a first message with pictures often does. Claude
//! Code only appends to a transcript, so a scan can be brought up to date by reading what was
//! added since.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

use serde_json::Value;

use crate::begun::begun;
use crate::launch::Launch;
use crate::opening::Opening;
use crate::title::{MAX_TITLE, PromptTitle, is_control};

/// Bytes from the start whose records are looked at for the first message.
pub const HEAD_SCAN: u64 = 1024 * 1024;
/// Of a record this long or longer, only its start is looked at.
pub(crate) const MAX_RECORD: u64 = 16 * 1024 * 1024;
/// Bytes from the end looked at for titles. They are written mid-file too, so it is generous.
pub const TAIL_SCAN: u64 = 4 * 1024 * 1024;
/// Longest working directory taken from a transcript, in bytes.
pub const MAX_CWD: usize = 4096;
const MAX_TIMESTAMP: usize = 64;
/// Records of one kind tried from the end before giving up on it, as history.py does.
const TITLE_TRIES: usize = 8;

/// Claude Code's titles: the latest of each kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Titles {
    /// Given with `/rename`.
    pub custom: Option<String>,
    /// Made up by Claude Code.
    pub ai: Option<String>,
    /// Older Claude Code's summary.
    pub summary: Option<String>,
}

impl Titles {
    /// The latest titles in `text`, a run of records.
    pub fn read(text: &str) -> Self {
        Self {
            custom: last_title(text, "custom-title", "customTitle"),
            ai: last_title(text, "ai-title", "aiTitle"),
            summary: last_title(text, "summary", "summary"),
        }
    }

    /// The title to show and whether a person gave it.
    pub fn best(&self) -> (Option<&str>, bool) {
        match &self.custom {
            Some(custom) => (Some(custom), true),
            None => (self.ai.as_deref().or(self.summary.as_deref()), false),
        }
    }

    /// Takes the titles found later in the file over these.
    fn update(&mut self, later: Self) {
        let Self {
            custom,
            ai,
            summary,
        } = later;
        self.custom = custom.or(self.custom.take());
        self.ai = ai.or(self.ai.take());
        self.summary = summary.or(self.summary.take());
    }
}

/// One transcript as a list shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transcript {
    /// The working directory of the first record read that names one.
    pub cwd: Option<String>,
    /// The `timestamp` of the first record that has one, as written.
    pub created_at: Option<String>,
    /// The title its first person-written message makes or, while there is none, the first
    /// command Claude answered; `None` until there is either.
    pub prompt: Option<PromptTitle>,
    pub titles: Titles,
    /// By the records read: the head's up to the first message and the tail's.
    pub launch: Launch,
}

impl Transcript {
    /// Whether it is a conversation at all: someone wrote in it, gave a command Claude
    /// answered, or gave it a name.
    pub fn is_conversation(&self) -> bool {
        self.prompt.is_some() || self.titles.custom.is_some()
    }

    /// Whether it only ever ran headless, as far as was read.
    pub fn is_headless(&self) -> bool {
        self.launch == Launch::Headless
    }

    /// Takes what this record says of where and when it started and how it ran.
    fn learn(&mut self, record: &Value) {
        if self.cwd.is_none() {
            self.cwd = cwd_of(record);
        }
        if self.created_at.is_none()
            && let Some(at) = record.get("timestamp").and_then(Value::as_str)
            && !at.is_empty()
            && at.len() <= MAX_TIMESTAMP
        {
            self.created_at = Some(at.to_owned());
        }
        if let Some(entrypoint) = record.get("entrypoint").and_then(Value::as_str) {
            self.launch.see(entrypoint);
        }
    }
}

/// A transcript read up to some length, which can be continued when the file grows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptScan {
    pub transcript: Transcript,
    opening: Opening,
    /// The file's length when it was last read.
    len: u64,
    /// Where the head's next record starts.
    head_end: u64,
    is_head_done: bool,
    /// Where the next look for titles and entrypoints starts: just after the last whole record
    /// looked at.
    tail_end: u64,
    /// `tail_end` is where a record starts, not somewhere inside one.
    is_tail_aligned: bool,
}

impl TranscriptScan {
    /// Reads a transcript of `len` bytes.
    pub fn read<F: Read + Seek>(file: &mut F, len: u64) -> io::Result<Self> {
        let mut scan = Self {
            transcript: Transcript::default(),
            opening: Opening::default(),
            len,
            head_end: 0,
            is_head_done: false,
            tail_end: len.saturating_sub(TAIL_SCAN),
            is_tail_aligned: len <= TAIL_SCAN,
        };
        scan.read_head(file, len)?;
        scan.read_tail(file, len)?;
        Ok(scan)
    }

    /// The length it was read to.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Brings the scan up to `len` bytes, reading only what was added since; a file that did
    /// not grow is read again from the start.
    pub fn grow<F: Read + Seek>(&mut self, file: &mut F, len: u64) -> io::Result<()> {
        if len < self.len {
            *self = Self::read(file, len)?;
            return Ok(());
        }
        // Past the usual window, titles are taken from the window as a first read would.
        let window = len.saturating_sub(TAIL_SCAN);
        if window > self.tail_end {
            self.tail_end = window;
            self.is_tail_aligned = false;
        }
        self.len = len;
        self.read_head(file, len)?;
        self.read_tail(file, len)
    }

    /// Whether the rest of the head has nothing more to say. A command's title still makes
    /// way for a first message.
    fn is_head_known(&self) -> bool {
        self.transcript.cwd.is_some()
            && self.transcript.created_at.is_some()
            && self.opening.is_message()
    }

    fn read_head<F: Read + Seek>(&mut self, file: &mut F, len: u64) -> io::Result<()> {
        if self.is_head_done || len <= self.head_end {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.head_end))?;
        let mut reader = BufReader::with_capacity(64 * 1024, file.take(len - self.head_end));
        let mut line = Vec::new();
        while !self.is_head_done {
            line.clear();
            let mut next = reader.by_ref().take(MAX_RECORD);
            let read = next.read_until(b'\n', &mut line)? as u64;
            if read == 0 {
                break;
            }
            let is_whole = line.last() == Some(&b'\n');
            let is_too_long = !is_whole && read == MAX_RECORD;
            let record = head_record(&line);
            // A record still being written is read again once it is whole; one that is whole
            // without its line break is taken as it is.
            if !is_whole && !is_too_long && !record.is_object() {
                break;
            }
            self.transcript.learn(&record);
            let title = if is_too_long {
                self.opening.see_start(&record)
            } else {
                self.opening.see(&record)
            };
            if title.is_some() {
                self.transcript.prompt = title;
            }
            self.head_end += read;
            self.is_head_done = self.head_end >= HEAD_SCAN || self.is_head_known();
        }
        Ok(())
    }

    fn read_tail<F: Read + Seek>(&mut self, file: &mut F, len: u64) -> io::Result<()> {
        if len <= self.tail_end {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.tail_end))?;
        let mut data = Vec::new();
        file.take(len - self.tail_end).read_to_end(&mut data)?;
        // A window that starts inside a record begins with the next one.
        let start = if self.is_tail_aligned {
            0
        } else {
            match data.iter().position(|byte| *byte == b'\n') {
                Some(found) => found + 1,
                None => return Ok(()),
            }
        };
        let text = String::from_utf8_lossy(&data[start..]);
        self.transcript.titles.update(Titles::read(&text));
        self.transcript.launch.read(&text);
        if self.is_head_done && self.transcript.cwd.is_none() {
            self.transcript.cwd = first_cwd(&text);
        }
        // The head may stop short of the reply to a command, as after one with large pictures.
        let seen = self.head_end.saturating_sub(self.tail_end);
        let seen = usize::try_from(seen).unwrap_or(usize::MAX);
        if let Some(rest) = data.get(start.max(seen)..)
            && let Some(title) = self.opening.see_replies(rest)
        {
            self.transcript.prompt = Some(title);
        }
        // The last record may still be written: the next look starts with it.
        if let Some(last) = data.iter().rposition(|byte| *byte == b'\n') {
            self.tail_end += last as u64 + 1;
            self.is_tail_aligned = true;
        }
        Ok(())
    }
}

/// The record in a line of the head, `Null` for a damaged one; of one too long to be read
/// whole, what its start says.
pub(crate) fn head_record(line: &[u8]) -> Value {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    if line.len() as u64 >= MAX_RECORD {
        begun(line)
    } else {
        serde_json::from_slice(line).unwrap_or_default()
    }
}

fn cwd_of(record: &Value) -> Option<String> {
    let cwd = record.get("cwd").and_then(Value::as_str)?;
    (!cwd.is_empty() && cwd.len() <= MAX_CWD).then(|| cwd.to_owned())
}

/// The working directory of the first record in `text`, a run of records, that names one.
fn first_cwd(text: &str) -> Option<String> {
    text.lines()
        .filter(|line| line.contains("\"cwd\""))
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|record| cwd_of(&record))
}

/// The latest `kind` record's `field` in `text`, by history.py's `last_title`: the record is
/// found by its quoted type and must really be one, else up to [`TITLE_TRIES`] earlier ones are.
fn last_title(text: &str, kind: &str, field: &str) -> Option<String> {
    let mark = format!("\"{kind}\"");
    let mut end = text.len();
    for _ in 0..TITLE_TRIES {
        let at = text[..end].rfind(&mark)?;
        let start = text[..at].rfind('\n').map_or(0, |found| found + 1);
        let stop = text[at..].find('\n').map_or(text.len(), |found| at + found);
        if let Ok(record) = serde_json::from_str::<Value>(&text[start..stop])
            && record.get("type").and_then(Value::as_str) == Some(kind)
            && let Some(value) = record.get(field).and_then(Value::as_str)
            && !value.trim().is_empty()
        {
            return Some(one_line(value, MAX_TITLE));
        }
        end = start;
    }
    None
}

/// One line of at most `limit` characters, without control characters.
pub fn one_line(text: &str, limit: usize) -> String {
    let kept: String = text
        .chars()
        .filter(|c| !is_control(*c))
        .take(limit.saturating_mul(4))
        .collect();
    kept.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}

#[cfg(test)]
#[path = "transcript_tests.rs"]
mod tests;
