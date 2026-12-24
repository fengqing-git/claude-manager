//! Where each shown record of a transcript is, found in one streamed pass and brought up to
//! date by reading only what was added, as Claude Code only appends. It keeps what joins
//! records (the conversation's chain, each call's result, subagent and last word) as keys and
//! places, never their text, so pages read their own records again.
//!
//! Unlike `history.py`, a record it cannot take (nested too deep for the JSON reader, or with
//! a uuid or message id that is no text) is left out rather than failing the whole read, and
//! Claude Code's titles come from every record read rather than from the last 4 MiB only.

use std::collections::HashMap;
use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::io;
use std::time::SystemTime;

use jiff::Timestamp;
use serde_json::Value;

use super::branch;
use super::lines::{Bytes, Lines, byte_at, read_at};
use super::record::{self, Draft, Notification, TitleKind, drafts, flag};
use super::storage::{Identity, Stat};
use super::{MAX_RECORD, MAX_RECORD_ITEMS, MAX_RECORDS};
use crate::prompt::is_truthy;
use crate::transcript::{MAX_CWD, Titles, one_line};
use crate::{MAX_TITLE, MAX_TITLE_SCAN};

pub(crate) type Key = u64;

/// Records other than messages looked through between a background task's last word and the
/// message it follows.
const MAX_BETWEEN: usize = 256;

/// What a read of a transcript left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Skipped {
    /// Bytes before the newest part of a transcript too long to read whole.
    pub bytes: u64,
    /// Lines as long as a record may be, or longer.
    pub long_lines: u64,
    /// Records or items past the reader's limits.
    pub lost_records: u64,
    /// Lines that are not a record: not JSON, nested too deep, or not an object.
    pub unreadable_lines: u64,
}

impl Skipped {
    /// Whether records of the conversation were left out, as `history.py` would say.
    pub fn is_partial(&self) -> bool {
        self.bytes > 0 || self.long_lines > 0 || self.lost_records > 0
    }
}

/// One record that shows items or brings results.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Entry {
    pub(crate) offset: u64,
    pub(crate) len: u32,
    /// Unix milliseconds; [`i64::MIN`] when no record before it said.
    pub(crate) at: i64,
    pub(crate) uuid: Option<Key>,
    pub(crate) message: Option<Key>,
    pub(crate) items: u16,
    /// Calls its items end with, which a run of calls on the next record may go on from.
    pub(crate) tail_calls: u16,
}

/// Whether the record marks where Claude Code summarized the conversation so far.
fn is_summary_mark(record: &Value) -> bool {
    record::kind(record) == Some("system")
        && record.get("subtype").and_then(Value::as_str) == Some("compact_boundary")
}

#[derive(Debug)]
pub(crate) struct Index {
    pub(crate) file: Identity,
    pub(crate) start: u64,
    /// Where the next read goes on: just after the last whole record.
    end: u64,
    /// The end of a last record taken in before its line break came.
    provisional: Option<u64>,
    /// A last line too long to keep, already counted.
    long_at: Option<u64>,
    pub(crate) len: u64,
    pub(crate) modified: Option<SystemTime>,
    /// When the file was made: the time of records before any that says, the same however
    /// the file grows.
    pub(crate) created: Option<SystemTime>,
    pub(crate) skipped: Skipped,
    keys: RandomState,
    pub(crate) entries: Vec<Entry>,
    parents: HashMap<Key, Option<Key>>,
    /// The last message before each summary (`/compact`), by the summary's own record.
    summarized: HashMap<Key, Key>,
    leaf: Option<Key>,
    first_uuid: HashMap<Key, u32>,
    first_call: HashMap<Key, (u32, u16)>,
    results: HashMap<Key, (u32, u16)>,
    agents: HashMap<Key, u32>,
    notifications: HashMap<Key, u32>,
    /// The ids of calls the CLI moved to the background, by the task each goes on as: all that
    /// such a task's last word names.
    moved: HashMap<Key, String>,
    pub(crate) titles: Titles,
    pub(crate) first_prompt: Option<String>,
    pub(crate) cwd: Option<String>,
    last_at: i64,
    /// Entries shown, oldest first: on the conversation's current line.
    pub(crate) shown: Vec<u32>,
}

impl Index {
    /// Reads `file` from `start` on.
    pub(crate) fn build(file: &mut dyn Bytes, stat: &Stat, start: u64) -> io::Result<Self> {
        let len = stat.len;
        let mut index = Self {
            file: stat.identity,
            start,
            end: start,
            provisional: None,
            long_at: None,
            len: start,
            modified: stat.modified,
            created: stat.created,
            skipped: Skipped::default(),
            keys: RandomState::new(),
            entries: Vec::new(),
            parents: HashMap::new(),
            summarized: HashMap::new(),
            leaf: None,
            first_uuid: HashMap::new(),
            first_call: HashMap::new(),
            results: HashMap::new(),
            agents: HashMap::new(),
            notifications: HashMap::new(),
            moved: HashMap::new(),
            titles: Titles::default(),
            first_prompt: None,
            cwd: None,
            last_at: i64::MIN,
            shown: Vec::new(),
        };
        if start > 0 {
            // The window starts inside a record, or just before one: as history.py, the line
            // it starts on goes.
            let mut lines = Lines::new(&mut *file, start, len, MAX_RECORD)?;
            let mut line = Vec::new();
            let skipped = lines.next_into(&mut line)?.map_or(0, |info| info.len);
            index.end = start + skipped;
            index.skipped.bytes = index.end;
        }
        index.read_on(file, len)?;
        Ok(index)
    }

    /// Brings the index up to the file as it is now by reading what was added. False when it
    /// has to be read anew: it shrank, was replaced or changed its last record.
    pub(crate) fn follow(&mut self, file: &mut dyn Bytes, stat: &Stat) -> io::Result<bool> {
        if stat.identity != self.file || stat.len < self.len {
            return Ok(false);
        }
        if stat.len == self.len {
            return Ok(true);
        }
        self.modified = stat.modified;
        if let Some(end) = self.provisional.take() {
            if byte_at(file, end)? != Some(b'\n') {
                return Ok(false);
            }
            self.end = end + 1;
        }
        self.read_on(file, stat.len)?;
        Ok(true)
    }

    fn read_on(&mut self, file: &mut dyn Bytes, len: u64) -> io::Result<()> {
        let mut lines = Lines::new(&mut *file, self.end, len, MAX_RECORD)?;
        let mut line = Vec::new();
        while let Some(info) = lines.next_into(&mut line)? {
            if info.is_too_long {
                if self.long_at != Some(info.offset) {
                    self.skipped.long_lines += 1;
                }
                if !info.is_terminated {
                    self.long_at = Some(info.offset);
                    break;
                }
                self.end = info.offset + info.len;
                continue;
            }
            let parsed = serde_json::from_slice::<Value>(&line).ok();
            let record = parsed.filter(Value::is_object);
            if !info.is_terminated {
                // Still being written, or whole without its line break: taken only once it reads.
                if let Some(record) = record {
                    self.take(&record, info.offset, info.len);
                    self.provisional = Some(info.offset + info.len);
                }
                break;
            }
            match record {
                Some(record) => self.take(&record, info.offset, info.len),
                None if !line.iter().all(u8::is_ascii_whitespace) => {
                    self.skipped.unreadable_lines += 1;
                }
                None => {}
            }
            self.end = info.offset + info.len;
        }
        self.len = len;
        self.shown = branch::shown(&self.entries, &self.parents, &self.summarized, self.leaf);
        Ok(())
    }

    pub(crate) fn key(&self, text: &str) -> Key {
        self.keys.hash_one(text)
    }

    /// About how many bytes it takes in memory: its tables as allocated, and its texts.
    pub(crate) fn bytes(&self) -> usize {
        fn table<K, V>(map: &HashMap<K, V>) -> usize {
            map.capacity() * (std::mem::size_of::<(K, V)>() + 1)
        }
        let titles = [&self.titles.custom, &self.titles.ai, &self.titles.summary]
            .into_iter()
            .chain([&self.first_prompt, &self.cwd])
            .map(|text| text.as_ref().map_or(0, String::len))
            .sum::<usize>();
        self.entries.capacity() * std::mem::size_of::<Entry>()
            + self.shown.capacity() * std::mem::size_of::<u32>()
            + table(&self.parents)
            + table(&self.summarized)
            + table(&self.first_uuid)
            + table(&self.first_call)
            + table(&self.results)
            + table(&self.agents)
            + table(&self.notifications)
            + table(&self.moved)
            + self.moved.values().map(String::len).sum::<usize>()
            + titles
    }

    fn take(&mut self, record: &Value, offset: u64, len: u64) {
        if flag(record, "isSidechain") {
            return;
        }
        self.learn(record);
        let uuid = record
            .get("uuid")
            .and_then(Value::as_str)
            .map(|uuid| self.key(uuid));
        if let Some(uuid) = uuid {
            let parent = record
                .get("parentUuid")
                .filter(|parent| is_truthy(parent))
                .or_else(|| record.get("logicalParentUuid"))
                .and_then(Value::as_str)
                .map(|parent| self.key(parent));
            if self.parents.len() < MAX_RECORDS || self.parents.contains_key(&uuid) {
                self.parents.insert(uuid, parent);
            } else {
                self.skipped.lost_records += 1;
            }
            if let Some(last) = self.leaf
                && self.summarized.len() < MAX_RECORDS
                && is_summary_mark(record)
            {
                self.summarized.insert(uuid, last);
            }
        }
        let is_message = matches!(record::kind(record), Some("user" | "assistant"));
        if is_message {
            self.leaf = uuid.or(self.leaf);
        }
        let mut shown = drafts(record);
        if shown.len() > MAX_RECORD_ITEMS {
            shown.truncate(MAX_RECORD_ITEMS);
            self.skipped.lost_records += 1;
        }
        shown.retain(|draft| match draft {
            Draft::TaskEnded(word) => self.starter_of(word).is_some(),
            _ => true,
        });
        let results = record::tool_results(record);
        if shown.is_empty() && results.is_empty() {
            return;
        }
        if !is_message && uuid.is_some_and(|uuid| self.follows_leaf(uuid)) {
            self.leaf = uuid;
        }
        let Ok(at) = u32::try_from(self.entries.len()) else {
            return;
        };
        if self.entries.len() >= MAX_RECORDS {
            self.skipped.lost_records += 1;
            return;
        }
        if self.first_prompt.is_none()
            && is_message
            && let Some(Draft::User { text, .. }) = shown.first()
        {
            self.first_prompt = Some(text.chars().take(MAX_TITLE_SCAN).collect());
        }
        let items = shown.iter().filter(|draft| draft.has_row()).count();
        for (position, draft) in shown.iter().enumerate() {
            match draft {
                Draft::Tool { call, .. } => {
                    let position = u16::try_from(position).unwrap_or(u16::MAX);
                    let call = self.key(call);
                    self.first_call.entry(call).or_insert((at, position));
                }
                Draft::TaskEnded(word) => {
                    let Some(call) = self.starter_of(word).map(|call| self.key(call)) else {
                        continue;
                    };
                    // One row per task: an earlier word for the same call is no longer shown.
                    if let Some(earlier) = self.notifications.insert(call, at)
                        && let Some(entry) = self.entries.get_mut(earlier as usize)
                    {
                        entry.items = entry.items.saturating_sub(1);
                    }
                }
                _ => {}
            }
        }
        let agent = record::started_agent(record).is_some();
        for (block, name) in &results {
            if let Some(task) = record::moved_to(record, *block) {
                // The first says it for good: what a word was found to be about never changes.
                let task = self.key(task);
                self.moved.entry(task).or_insert_with(|| name.clone());
            }
            let call = self.key(name);
            let block = u16::try_from(*block).unwrap_or(u16::MAX);
            self.results.insert(call, (at, block));
            if agent {
                self.agents.insert(call, at);
            }
        }
        let message = record
            .get("message")
            .and_then(|message| message.get("id"))
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty() && record::kind(record) == Some("assistant"))
            .map(|id| self.key(id));
        if items > 0
            && let Some(uuid) = uuid
        {
            self.first_uuid.entry(uuid).or_insert(at);
        }
        let tail_calls = shown
            .iter()
            .rev()
            .take_while(|draft| draft.is_call())
            .count();
        self.entries.push(Entry {
            offset,
            len: u32::try_from(len).unwrap_or(u32::MAX),
            at: self.last_at,
            uuid,
            message,
            items: u16::try_from(items).unwrap_or(0),
            tail_calls: u16::try_from(tail_calls).unwrap_or(0),
        });
    }

    /// Whether the conversation went on from its last message to record `uuid`, with no other
    /// message in between.
    fn follows_leaf(&self, uuid: Key) -> bool {
        let before = |at: &Key| self.parents.get(at).copied().flatten();
        std::iter::successors(Some(uuid), before)
            .take(MAX_BETWEEN)
            .any(|at| Some(at) == self.leaf)
    }

    /// The call whose task `word` ends, when the word or an earlier record says which that is.
    pub(crate) fn starter_of<'a>(&'a self, word: &'a Notification) -> Option<&'a str> {
        word.call.as_deref().or_else(|| {
            let task = self.key(word.task.as_deref()?);
            self.moved.get(&task).map(String::as_str)
        })
    }

    /// The record's time, place and titles.
    fn learn(&mut self, record: &Value) {
        if let Some(at) = record
            .get("timestamp")
            .and_then(Value::as_str)
            .filter(|at| at.len() <= 64)
            .and_then(|at| at.parse::<Timestamp>().ok())
        {
            self.last_at = at.as_millisecond();
        }
        if self.cwd.is_none()
            && let Some(cwd) = record.get("cwd").and_then(Value::as_str)
            && !cwd.is_empty()
            && cwd.len() <= MAX_CWD
        {
            self.cwd = Some(cwd.to_owned());
        }
        if let Some((kind, title)) = record::title(record) {
            let title = Some(one_line(title, MAX_TITLE));
            match kind {
                TitleKind::Custom => self.titles.custom = title,
                TitleKind::Ai => self.titles.ai = title,
                TitleKind::Summary => self.titles.summary = title,
            }
        }
    }

    /// The record of entry `at`, read again.
    pub(crate) fn record(
        &self,
        file: &mut dyn Bytes,
        at: u32,
    ) -> Result<Value, super::HistoryError> {
        let entry = self
            .entries
            .get(at as usize)
            .ok_or(super::HistoryError::Changed)?;
        let bytes =
            read_at(file, entry.offset, u64::from(entry.len)).map_err(super::HistoryError::Read)?;
        serde_json::from_slice::<Value>(&bytes).map_err(super::HistoryError::Moved)
    }

    /// The entry that starts at `offset`.
    pub(crate) fn entry_at(&self, offset: u64) -> Option<u32> {
        let at = self
            .entries
            .binary_search_by_key(&offset, |entry| entry.offset)
            .ok()?;
        u32::try_from(at).ok()
    }

    pub(crate) fn first_with_uuid(&self, uuid: &str) -> Option<u32> {
        self.first_uuid.get(&self.key(uuid)).copied()
    }

    pub(crate) fn first_call(&self, call: &str) -> Option<(u32, u16)> {
        self.first_call.get(&self.key(call)).copied()
    }

    pub(crate) fn result_of(&self, call: &str) -> Option<(u32, u16)> {
        self.results.get(&self.key(call)).copied()
    }

    pub(crate) fn agent_of(&self, call: &str) -> Option<u32> {
        self.agents.get(&self.key(call)).copied()
    }

    pub(crate) fn last_word_of(&self, call: &str) -> Option<u32> {
        self.notifications.get(&self.key(call)).copied()
    }
}
