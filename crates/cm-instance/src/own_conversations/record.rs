//! Bringing two copies of one conversation's record together, line by line: the rules of
//! `cm-conversations-migrate` in Linux, which does the same for its own disk. Lines are only ever
//! added at the end; two versions that went on differently stay two. Blocking.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Write as _};

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest as _, Sha256};

pub(super) const CHUNK: u64 = 1024 * 1024;
const TAIL: u64 = 64 * 1024;
const BOUNDARY: &str = "compact_boundary";
const SPOKEN: [&str; 2] = ["user", "assistant"];
/// Kinds of lines that say how the whole conversation is, so that the last one counts.
const STATES: [&str; 8] = [
    "agent-name",
    "ai-title",
    "custom-title",
    "last-prompt",
    "mode",
    "permission-mode",
    "relocated",
    "session-owner",
];
/// How often the last lines are written again while a running Claude Code goes on writing.
const MAX_ROUNDS: usize = 20;
/// Written at once at most.
const MAX_WRITE: usize = 64 << 20;

type Digest = [u8; 32];

/// Up to `length` bytes from `start` on; fewer only where the file ends.
pub(super) fn read_range(file: &File, start: u64, length: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; usize::try_from(length).map_err(io::Error::other)?];
    let mut filled = 0;
    while filled < bytes.len() {
        match read_at(file, &mut bytes[filled..], start + filled as u64) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    bytes.truncate(filled);
    Ok(bytes)
}

#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buffer, offset)
}

#[cfg(windows)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buffer, offset)
}

/// How many of the first `length` bytes two files have in common.
pub(super) fn shared_length(one: &File, other: &File, length: u64) -> io::Result<u64> {
    let mut done = 0;
    while done < length {
        let size = CHUNK.min(length - done);
        let (left, right) = (read_range(one, done, size)?, read_range(other, done, size)?);
        if left == right && left.len() as u64 == size {
            done += size;
            continue;
        }
        let same = left
            .iter()
            .zip(&right)
            .take_while(|(left, right)| left == right)
            .count();
        return Ok(done + same as u64);
    }
    Ok(done)
}

/// Enough for two files of one size and time: what differs between records is their end.
pub(super) fn ends_alike(one: &File, other: &File, size: u64) -> io::Result<bool> {
    let start = size.saturating_sub(TAIL);
    Ok(read_range(one, start, size - start)? == read_range(other, start, size - start)?)
}

/// Where the last complete line within the first `size` bytes ends.
pub(super) fn last_line_end(file: &File, size: u64) -> io::Result<u64> {
    let mut end = size;
    while end > 0 {
        let start = end.saturating_sub(TAIL);
        let bytes = read_range(file, start, end - start)?;
        if let Some(at) = bytes.iter().rposition(|byte| *byte == b'\n') {
            return Ok(start + at as u64 + 1);
        }
        end = start;
    }
    Ok(0)
}

/// A line of a record: where it is, its own id, the ids it goes on from, and its kind, which a
/// line that says nothing readable does not have.
#[derive(Debug, Clone)]
struct Line {
    start: u64,
    end: u64,
    digest: Digest,
    id: Option<String>,
    follows: Vec<String>,
    kind: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Said {
    uuid: Value,
    parent_uuid: Value,
    logical_parent_uuid: Value,
    r#type: Value,
    subtype: Value,
}

impl Line {
    fn of(text: &[u8], start: u64) -> Self {
        // A list would be taken for the fields in their order.
        let is_object = text.trim_ascii_start().starts_with(b"{");
        let said: Said = is_object
            .then(|| serde_json::from_slice(text).ok())
            .flatten()
            .unwrap_or_default();
        let kind = if said.subtype == BOUNDARY {
            Some(BOUNDARY.to_owned())
        } else {
            text_of(said.r#type)
        };
        Self {
            start,
            end: start + text.len() as u64,
            digest: Sha256::digest(text).into(),
            id: text_of(said.uuid),
            follows: [said.parent_uuid, said.logical_parent_uuid]
                .into_iter()
                .filter_map(text_of)
                .collect(),
            kind,
        }
    }

    fn is_one_of(&self, kinds: &[&str]) -> bool {
        self.kind
            .as_deref()
            .is_some_and(|kind| kinds.contains(&kind))
    }
}

fn text_of(value: Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text),
        _ => None,
    }
}

/// The lines a record holds after the start it shares with another copy of it.
pub(super) struct Rest<'a> {
    file: &'a File,
    start: u64,
    end: u64,
    /// How much of the file was read: past `end` when its last line lacked its end.
    size: u64,
    lines: Vec<Line>,
    digests: HashSet<Digest>,
    /// Where each line is last, by its id: the place behind it.
    places: HashMap<String, usize>,
}

impl<'a> Rest<'a> {
    pub(super) fn read(file: &'a File, start: u64, end: u64) -> io::Result<Self> {
        let mut rest = Self {
            file,
            start,
            end: start,
            size: end,
            lines: Vec::new(),
            digests: HashSet::new(),
            places: HashMap::new(),
        };
        rest.read_on(end)?;
        Ok(rest)
    }

    /// The complete lines within the first `size` bytes.
    pub(super) fn read_complete(file: &'a File, start: u64, size: u64) -> io::Result<Self> {
        let end = last_line_end(file, size)?;
        let mut rest = Self::read(file, start, end)?;
        rest.size = size;
        Ok(rest)
    }

    fn read_on(&mut self, end: u64) -> io::Result<()> {
        // What was read and not yet taken as lines begins at `self.end`.
        let mut ahead: Vec<u8> = Vec::new();
        loop {
            let from = self.end + ahead.len() as u64;
            let more = read_range(self.file, from, CHUNK.min(end.saturating_sub(from)))?;
            let is_last = more.is_empty();
            let searched = ahead.len();
            ahead.extend_from_slice(&more);
            let mut taken = 0;
            let mut from = searched;
            while let Some(at) = ahead[from..].iter().position(|byte| *byte == b'\n') {
                let next = from + at + 1;
                self.take(&ahead[taken..next]);
                (taken, from) = (next, next);
            }
            if is_last {
                if taken < ahead.len() {
                    self.take(&ahead[taken..]);
                }
                return Ok(());
            }
            ahead.drain(..taken);
        }
    }

    /// Takes over the next line, `text` with what ends it.
    fn take(&mut self, text: &[u8]) {
        let start = self.end;
        self.end += text.len() as u64;
        let is_ended = text.ends_with(b"\n");
        let length = text
            .iter()
            .rposition(|byte| !matches!(byte, b'\r' | b'\n'))
            .map_or(0, |at| at + 1);
        if length == 0 {
            return;
        }
        let line = Line::of(&text[..length], start);
        if line.kind.is_none() && !is_ended {
            return;
        }
        self.digests.insert(line.digest);
        if let Some(id) = &line.id {
            self.places.insert(id.clone(), self.lines.len() + 1);
        }
        self.lines.push(line);
    }

    fn has(&self, line: &Line) -> bool {
        self.digests.contains(&line.digest)
    }

    fn has_id(&self, id: &str) -> bool {
        self.places.contains_key(id)
    }

    /// The place behind whichever of the line of its id and those it goes on from comes last
    /// here. A line without an id does not tell: Claude Code ends every turn with the same few.
    fn place_of(&self, line: &Line) -> usize {
        let Some(id) = &line.id else {
            return 0;
        };
        let ids = std::iter::once(id).chain(&line.follows);
        let places = ids.filter_map(|id| self.places.get(id));
        places.copied().max().unwrap_or(0)
    }

    /// Adds lines of the files they are from at the end, all at once, so that nobody else's get
    /// in between and none is left without those that belong behind it; where the first of them
    /// is now, as a running Claude Code may have written something before it.
    fn add(&mut self, parts: &[(&File, &[Line])], mut target: &File) -> io::Result<usize> {
        let size = self.file.metadata()?.len();
        let mut bytes = Vec::new();
        if size > 0 && read_range(self.file, size - 1, 1)? != b"\n" {
            bytes.push(b'\n');
        }
        let mut added = Vec::new();
        for (source, lines) in parts {
            for line in *lines {
                let length = line.end - line.start;
                let text = read_range(source, line.start, length)?;
                if text.len() as u64 != length {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                bytes.extend_from_slice(&text);
                bytes.push(b'\n');
                added.push(line.digest);
                if bytes.len() >= MAX_WRITE {
                    target.write_all(&bytes)?;
                    bytes.clear();
                }
            }
        }
        target.write_all(&bytes)?;
        let before = self.lines.len();
        let size = self.file.metadata()?.len();
        self.read_on(last_line_end(self.file, size)?)?;
        let new = self.lines[before..].iter();
        let found: Vec<Digest> = new.map(|line| line.digest).collect();
        // By all of them, as a line may say the same as another one of them; unless somebody
        // wrote in between.
        let mut places = 0..found.len();
        places
            .find(|place| found[*place..].starts_with(&added))
            .or_else(|| found.iter().position(|one| added.first() == Some(one)))
            .map(|place| before + place)
            .ok_or_else(|| io::Error::other("what was added cannot be read"))
    }
}

/// Whether somebody goes on with the conversation meanwhile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Use {
    /// Claude Code in Linux has it open, so both copies are of one conversation.
    pub(super) is_open: bool,
    /// It may still write to the account's own copy, of which only the complete lines count
    /// then. They are later than what the other had when it was read.
    pub(super) is_written: bool,
}

/// Completes `theirs` with the lines only `ours` has, when the two are one conversation cut in
/// two: one side goes on from the other, or a running Claude Code goes on from ours. `false` when
/// they are two versions, of which nothing is touched.
///
/// Lines are linked by their ids, but the last line counts as the end of the conversation, and a
/// long record is read from its last compaction on. So lines of theirs that are later than those
/// added are written once more behind them.
pub(super) fn join(
    ours: &Rest<'_>,
    theirs: &mut Rest<'_>,
    by: Use,
    target: impl FnOnce() -> io::Result<File>,
) -> io::Result<bool> {
    let lacking: Vec<&Line> = ours.lines.iter().filter(|line| !theirs.has(line)).collect();
    // A line theirs has in other words was changed there, and stays as they say it.
    let missing: Vec<&Line> = lacking
        .iter()
        .copied()
        .filter(|line| line.id.as_deref().is_none_or(|id| !theirs.has_id(id)))
        .collect();
    let Some(last) = missing.last() else {
        return Ok(lacking.is_empty());
    };
    if missing.len() < lacking.len() && !by.is_open {
        return Ok(false);
    }
    // Where they belong: behind all that was there before the last of them.
    let mut place = ours
        .lines
        .iter()
        .take_while(|line| line.start <= last.start)
        .map(|line| theirs.place_of(line))
        .max()
        .unwrap_or(0);
    let own: HashSet<&str> = missing
        .iter()
        .filter_map(|line| line.id.as_deref())
        .collect();
    let behind = &theirs.lines[place..];
    let is_theirs_later = behind
        .iter()
        .any(|line| line.follows.iter().any(|id| own.contains(id.as_str())));
    let is_linked = ours.start > 0
        || missing
            .iter()
            .any(|line| line.follows.iter().any(|id| theirs.has_id(id)));
    let is_ours_later =
        !own.is_empty() && is_linked && !behind.iter().any(|line| line.is_one_of(&SPOKEN));
    if !(by.is_open || is_theirs_later || is_ours_later) {
        return Ok(false);
    }
    let missing: Vec<Line> = missing.into_iter().cloned().collect();
    // But for what is written to theirs from now on.
    let is_ours_last = !is_theirs_later && (!by.is_open || by.is_written);
    if is_ours_last {
        place = theirs.lines.len();
    }
    let target = target()?;
    let (file, end) = (theirs.file, theirs.end);
    let mut later = Vec::new();
    // Unless there is more by now, or a last line that lacks its end.
    if end == file.metadata()?.len() {
        later = latest(&theirs.lines[place..]);
        place = theirs.lines.len();
    }
    let mut first = theirs.add(&[(ours.file, &missing), (file, &later)], &target)?;
    let mut added = missing.len() + later.len();
    // A last line that still lacks its end is nobody's last word.
    if is_ours_last && theirs.lines[place].end <= theirs.size {
        place += 1;
    }
    for _ in 0..MAX_ROUNDS {
        let later = latest(theirs.lines.get(place..first).unwrap_or_default());
        if later.is_empty() {
            break;
        }
        place = first + added;
        first = theirs.add(&[(file, &later)], &target)?;
        added = later.len();
    }
    target.sync_all()?;
    Ok(true)
}

/// What counts of them: all from the last compaction on, and the last word before it on how the
/// whole conversation is.
fn latest(lines: &[Line]) -> Vec<Line> {
    let said: Vec<&Line> = lines.iter().filter(|line| line.kind.is_some()).collect();
    let cut = said
        .iter()
        .rposition(|line| line.is_one_of(&[BOUNDARY]))
        .unwrap_or(0);
    let mut kept: Vec<&Line> = Vec::new();
    for line in said[..cut].iter().filter(|line| line.is_one_of(&STATES)) {
        match kept.iter_mut().find(|other| other.kind == line.kind) {
            Some(other) => *other = line,
            None => kept.push(line),
        }
    }
    kept.extend(&said[cut..]);
    kept.into_iter().cloned().collect()
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;
