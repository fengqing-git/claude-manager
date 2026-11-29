//! The whole text of a reply or thinking that a live conversation let go of to save memory,
//! found again in its record by what memory still knows of it ([`TextPrint`]): a block of an
//! assistant record whose text, cut as memory cut it, is that one word for word. Only assistant
//! records at least as long as the text are read, one at a time and never the whole file: from
//! the person's message it came after on, then back from the newest, within a bound. Where a
//! text was found is remembered, so the pages after the first read that one record again.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fs::File;

use cm_chat::conversation::{BlockKind, TextPrint};
use serde::Deserialize;

use super::MAX_WINDOW;
use super::conversation::History;
use super::error::HistoryError;
use super::index::Index;
use super::lines::read_at;

/// Places remembered for each history.
const KEPT_PLACES: usize = 64;
/// Bytes of records one search reads at most.
const MAX_SEARCH_READ: u64 = MAX_WINDOW;

/// Where a text was found: its record, and its block there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    offset: u64,
    len: u32,
    block: u16,
}

/// The places of texts found, by the caller's names for them, the latest last.
#[derive(Debug, Default)]
pub(crate) struct Places {
    kept: VecDeque<(String, Place)>,
}

impl Places {
    fn get(&self, key: &str) -> Option<Place> {
        self.kept
            .iter()
            .find(|(kept, _)| kept == key)
            .map(|(_, place)| *place)
    }

    fn put(&mut self, key: &str, place: Place) {
        self.kept.retain(|(kept, _)| kept != key);
        if self.kept.len() >= KEPT_PLACES {
            self.kept.pop_front();
        }
        self.kept.push_back((key.to_owned(), place));
    }

    pub(crate) fn bytes(&self) -> usize {
        self.kept.capacity() * std::mem::size_of::<(String, Place)>()
            + self.kept.iter().map(|(key, _)| key.len()).sum::<usize>()
    }
}

/// Of a record, what a search reads: the rest is skipped, not kept.
#[derive(Deserialize)]
struct Record<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow)]
    message: Option<Message<'a>>,
}

#[derive(Deserialize)]
struct Message<'a> {
    #[serde(borrow, default)]
    content: Vec<Block<'a>>,
}

#[derive(Deserialize)]
struct Block<'a> {
    #[serde(rename = "type", borrow)]
    kind: Option<Cow<'a, str>>,
    #[serde(borrow)]
    text: Option<Cow<'a, str>>,
    #[serde(borrow)]
    thinking: Option<Cow<'a, str>>,
}

impl Block<'_> {
    fn text_of(&self, kind: BlockKind) -> Option<&str> {
        match (self.kind.as_deref()?, kind) {
            ("text", BlockKind::Text) => self.text.as_deref(),
            ("thinking", BlockKind::Thinking) => self.thinking.as_deref(),
            _ => None,
        }
    }
}

fn first_known<'a>(
    texts: impl Iterator<Item = (usize, Option<&'a str>)>,
    print: &TextPrint,
    only: Option<u16>,
) -> Option<(u16, String)> {
    texts
        .filter(|(at, _)| only.is_none_or(|only| usize::from(only) == *at))
        .find_map(|(at, text)| {
            let kept = print.kept(text?)?;
            Some((u16::try_from(at).ok()?, kept.to_owned()))
        })
}

/// [`found_in`] for a record whose blocks are not all of the shape [`Block`] reads.
fn found_loosely(bytes: &[u8], print: &TextPrint, only: Option<u16>) -> Option<(u16, String)> {
    let record: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    if record.get("type").and_then(serde_json::Value::as_str) != Some("assistant") {
        return None;
    }
    let blocks = record.get("message")?.get("content")?.as_array()?;
    let (kind, field) = match print.kind() {
        BlockKind::Text => ("text", "text"),
        BlockKind::Thinking => ("thinking", "thinking"),
    };
    let texts = blocks.iter().enumerate().map(|(at, block)| {
        let is_kind = block.get("type").and_then(serde_json::Value::as_str) == Some(kind);
        let text = block.get(field).and_then(serde_json::Value::as_str);
        (at, text.filter(|_| is_kind))
    });
    first_known(texts, print, only)
}

/// The block of the assistant record `bytes` that `print` knows, and what memory kept of it.
/// Bytes that are no JSON were not where the index had a record: the file changed under it.
fn found_in(
    bytes: &[u8],
    print: &TextPrint,
    only: Option<u16>,
) -> Result<Option<(u16, String)>, HistoryError> {
    let record: Record = match serde_json::from_slice(bytes) {
        Ok(record) => record,
        Err(error) if error.is_data() => return Ok(found_loosely(bytes, print, only)),
        Err(error) => return Err(HistoryError::Moved(error)),
    };
    if record.kind.as_deref() != Some("assistant") {
        return Ok(None);
    }
    let Some(message) = record.message else {
        return Ok(None);
    };
    let texts = message
        .content
        .iter()
        .enumerate()
        .map(|(at, block)| (at, block.text_of(print.kind())));
    Ok(first_known(texts, print, only))
}

/// The entries to look in, in order: assistant records the text fits in, from just after the
/// person's message `after` on, then back from the newest.
fn candidates<'a>(
    index: &'a Index,
    bytes: usize,
    after: Option<&str>,
) -> impl Iterator<Item = usize> + 'a {
    let all = index.entries.len();
    let start = after
        .and_then(|uuid| index.first_with_uuid(uuid))
        .map_or(all, |at| (at as usize + 1).min(all));
    (start..all).chain((0..start).rev()).filter(move |at| {
        let entry = &index.entries[*at];
        entry.message.is_some() && entry.len as usize >= bytes
    })
}

fn at_place(
    index: &Index,
    file: &mut File,
    print: &TextPrint,
    place: Place,
) -> Result<Option<String>, HistoryError> {
    let is_there = index
        .entry_at(place.offset)
        .and_then(|at| index.entries.get(at as usize))
        .is_some_and(|entry| entry.len == place.len);
    if !is_there {
        return Ok(None);
    }
    let bytes = read_at(file, place.offset, u64::from(place.len)).map_err(HistoryError::Read)?;
    Ok(found_in(&bytes, print, Some(place.block))?.map(|(_, text)| text))
}

fn search(
    index: &Index,
    file: &mut File,
    print: &TextPrint,
    after: Option<&str>,
    remembered: Option<Place>,
) -> Result<(Place, String), HistoryError> {
    if let Some(place) = remembered
        && let Some(text) = at_place(index, file, print, place)?
    {
        return Ok((place, text));
    }
    let mut read = 0_u64;
    for at in candidates(index, print.bytes(), after) {
        let entry = index.entries[at];
        read += u64::from(entry.len);
        if read > MAX_SEARCH_READ {
            break;
        }
        let bytes =
            read_at(file, entry.offset, u64::from(entry.len)).map_err(HistoryError::Read)?;
        if let Some((block, text)) = found_in(&bytes, print, None)? {
            let place = Place {
                offset: entry.offset,
                len: entry.len,
                block,
            };
            return Ok((place, text));
        }
    }
    Err(HistoryError::NoText)
}

impl History {
    /// The whole of a reply's or thinking's text that a live conversation let go of, as memory
    /// kept it: the record's block that `print` knows again. `key` names it among the places
    /// this history remembers; `after` is the uuid of the person's message it came after, as
    /// far as memory knew it.
    pub fn let_go_text(
        &mut self,
        key: &str,
        print: &TextPrint,
        after: Option<&str>,
    ) -> Result<String, HistoryError> {
        let remembered = self.places.get(key);
        let (place, text) =
            self.with_file(|index, file, _| search(index, file, print, after, remembered))?;
        self.places.put(key, place);
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_keep_the_latest() {
        let mut places = Places::default();
        for at in 0..(KEPT_PLACES as u64 + 2) {
            let place = Place {
                offset: at,
                len: 1,
                block: 0,
            };
            places.put(&format!("k{at}"), place);
        }
        assert_eq!(places.get("k0"), None);
        assert_eq!(places.get("k1"), None);
        assert_eq!(places.get("k2").map(|place| place.offset), Some(2));
        places.put(
            "k2",
            Place {
                offset: 9,
                len: 1,
                block: 0,
            },
        );
        assert_eq!(places.get("k2").map(|place| place.offset), Some(9));
        assert_eq!(places.kept.len(), KEPT_PLACES);
    }

    #[test]
    fn takes_only_a_block_of_its_kind_in_an_assistant_record() {
        let line = serde_json::json!({"type": "assistant", "message": {"content": [
            {"type": "tool_use", "id": "t", "name": "Write", "input": {"text": "s\"ame"}},
            {"type": "thinking", "thinking": "s\"ame", "signature": "x"},
            {"type": "text", "text": "s\"ame"},
        ]}})
        .to_string();
        let text = TextPrint::new(BlockKind::Text, "s\"ame");
        let found = |bytes: &[u8], print: &TextPrint, only| found_in(bytes, print, only).unwrap();
        assert_eq!(
            found(line.as_bytes(), &text, None),
            Some((2, "s\"ame".to_owned()))
        );
        let thinking = TextPrint::new(BlockKind::Thinking, "s\"ame");
        assert_eq!(found(line.as_bytes(), &thinking, None).unwrap().0, 1);
        assert_eq!(found(line.as_bytes(), &thinking, Some(2)), None);
        let user = serde_json::json!({"type": "user", "message": {"content": [
            {"type": "text", "text": "s\"ame"},
        ]}})
        .to_string();
        assert_eq!(found(user.as_bytes(), &text, None), None);
        let plain = serde_json::json!({"type": "user", "message": {"content": "s\"ame"}});
        assert_eq!(found(plain.to_string().as_bytes(), &text, None), None);
        let odd = serde_json::json!({"type": "assistant", "message": {"content": [
            {"type": "other", "text": {"not": "a string"}},
            "nor a block",
            {"type": "text", "text": "s\"ame"},
        ]}});
        assert_eq!(
            found(odd.to_string().as_bytes(), &text, None),
            Some((2, "s\"ame".to_owned()))
        );
        assert!(matches!(
            found_in(b"{\"type\": \"assistant\"", &text, None),
            Err(HistoryError::Moved(_))
        ));
    }
}
