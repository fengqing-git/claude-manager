//! One conversation's transcript, indexed once and read in pages: the newest page first, then
//! older ones by cursor, each bringing the index up to date with what the file gained. Also its
//! titles, the rest of a long item's text, and its images.

use std::fs::File;

use cm_chat_proto::limits::{
    ITEM_TEXT_PAGE_BYTES, KEPT_ITEMS, MAX_PAGE_BYTES, MAX_PAGE_ITEMS, cut_bytes,
};
use cm_chat_proto::{ChatImageChunk, ChatItem, ChatItemsPage, ItemBody, ItemTextPage};
use jiff::Timestamp;

use super::cursor;
use super::error::HistoryError;
use super::image::{self, MAX_IMAGE_INDEX};
use super::index::{Index, Skipped};
use super::item::{Reader, entry_of};
use super::let_go::Places;
use super::page::{Limits, collect, fallback_at};
use super::storage::Storage;
use crate::prompt::person_message;
use crate::transcript::one_line;
use crate::{MAX_TITLE, prompt_title};

/// What a read of the whole may hold, newest first, as `history.py` sends at most.
const MAX_READ_BYTES: usize = 24 * 1024 * 1024;
const MAX_AGENT_RUNS: usize = 200;
const MAX_ID: usize = 256;

/// A conversation read whole, within the limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// Oldest first; the newest [`KEPT_ITEMS`] at most.
    pub items: Vec<ChatItem>,
    /// Older items were left out: the cursor for `chat.items`.
    pub earlier: Option<String>,
    pub skipped: Skipped,
}

/// The conversation `storage` holds, read as `history.py` reads it, within the limits.
pub fn read(storage: Storage) -> Result<Read, HistoryError> {
    History::open(storage)?.read_all()
}

/// An indexed transcript. Blocking: async callers use `spawn_blocking`.
#[derive(Debug)]
pub struct History {
    storage: Storage,
    index: Index,
    /// Where the texts a live conversation let go of were found.
    pub(super) places: Places,
}

impl History {
    pub fn open(storage: Storage) -> Result<Self, HistoryError> {
        let mut file = storage.transcript()?;
        let index = Index::build(&mut file).map_err(HistoryError::Read)?;
        Ok(Self {
            storage,
            index,
            places: Places::default(),
        })
    }

    pub fn storage(&self) -> &Storage {
        &self.storage
    }

    /// About how many bytes the index and what it remembers take in memory.
    pub fn approx_bytes(&self) -> usize {
        std::mem::size_of::<Self>() + self.index.bytes() + self.places.bytes()
    }

    /// Runs `read` on the file as it is now; a record that moved under it has the index read
    /// anew and `read` run once more.
    pub(super) fn with_file<T>(
        &mut self,
        mut read: impl FnMut(&Index, &mut File, &Storage) -> Result<T, HistoryError>,
    ) -> Result<T, HistoryError> {
        let mut file = self.storage.transcript()?;
        self.index.refresh(&mut file).map_err(HistoryError::Read)?;
        match read(&self.index, &mut file, &self.storage) {
            Err(HistoryError::Changed | HistoryError::Moved(_)) => {
                self.index = Index::build(&mut file).map_err(HistoryError::Read)?;
                read(&self.index, &mut file, &self.storage)
            }
            other => other,
        }
    }

    /// The page of items before `cursor` (a page's `earlier`), the newest without one: at
    /// most `limit` items ([`MAX_PAGE_ITEMS`] when none is given) and [`MAX_PAGE_BYTES`].
    pub fn page(
        &mut self,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, HistoryError> {
        let limit = match limit {
            None => MAX_PAGE_ITEMS,
            Some(limit) if (1..=MAX_PAGE_ITEMS).contains(&limit) => limit,
            Some(_) => return Err(HistoryError::BadLimit),
        };
        let limits = Limits {
            items: limit as usize,
            bytes: MAX_PAGE_BYTES,
            agent_runs: MAX_AGENT_RUNS,
        };
        self.with_file(|index, file, storage| {
            let before = cursor.map(|text| cursor::parse(index, text)).transpose()?;
            let page = collect(index, file, storage, before, limits)?;
            Ok(ChatItemsPage {
                items: page.items,
                earlier: page.earlier.map(|address| cursor::encode(index, address)),
            })
        })
    }

    /// The newest [`KEPT_ITEMS`] items within 24 MiB, as `history.py` answers a read.
    pub fn read_all(&mut self) -> Result<Read, HistoryError> {
        let limits = Limits {
            items: KEPT_ITEMS,
            bytes: MAX_READ_BYTES,
            agent_runs: MAX_AGENT_RUNS,
        };
        self.with_file(|index, file, storage| {
            let page = collect(index, file, storage, None, limits)?;
            Ok(Read {
                items: page.items,
                earlier: page.earlier.map(|address| cursor::encode(index, address)),
                skipped: index.skipped,
            })
        })
    }

    /// Claude Code's own title for the conversation, and whether a person gave it.
    pub fn cli_title(&self) -> (Option<&str>, bool) {
        self.index.titles.best()
    }

    /// The title to show: Claude Code's, else the first message's.
    pub fn title(&self) -> Option<String> {
        if let (Some(title), _) = self.cli_title() {
            return Some(title.to_owned());
        }
        let prompt = self.index.first_prompt.as_deref()?;
        prompt_title(prompt)
            .title
            .or_else(|| Some(one_line(prompt, MAX_TITLE)).filter(|line| !line.is_empty()))
    }

    /// Where it started, as its first record that says.
    pub fn cwd(&self) -> Option<&str> {
        self.index.cwd.as_deref()
    }

    pub fn skipped(&self) -> Skipped {
        self.index.skipped
    }

    /// When the file last changed, as the index last saw it.
    pub fn updated_at(&self) -> Timestamp {
        self.index
            .modified
            .and_then(|modified| Timestamp::try_from(modified).ok())
            .unwrap_or(Timestamp::UNIX_EPOCH)
    }

    /// The text of item `item` from byte `offset` (a page's `next`, or 0), for an item that
    /// holds only part of it.
    pub fn item_text(&mut self, item: &str, offset: u32) -> Result<ItemTextPage, HistoryError> {
        if item.len() > MAX_ID {
            return Err(HistoryError::NoItem);
        }
        let text = self.with_file(|index, file, _| {
            let at = shown_entry(index, item).ok_or(HistoryError::NoItem)?;
            let mut reader = Reader {
                index,
                file,
                fallback_at: fallback_at(index),
                read: 0,
            };
            let built = reader.items(at, true)?;
            let found = built
                .into_iter()
                .find(|built| built.item.id == item)
                .ok_or(HistoryError::NoItem)?;
            found
                .full
                .or_else(|| own_text(&found.item.body))
                .ok_or(HistoryError::NoItem)
        })?;
        text_page(&text, offset)
    }

    /// Item `item` as a page holds it, unredacted: what a phone given `fullItems` reads of a
    /// tool call only the record holds.
    pub fn item(&mut self, item: &str) -> Result<ChatItem, HistoryError> {
        if item.len() > MAX_ID {
            return Err(HistoryError::NoItem);
        }
        self.with_file(|index, file, _| {
            let at = shown_entry(index, item).ok_or(HistoryError::NoItem)?;
            let mut reader = Reader {
                index,
                file,
                fallback_at: fallback_at(index),
                read: 0,
            };
            reader
                .items(at, false)?
                .into_iter()
                .find(|built| built.item.id == item)
                .map(|built| built.item)
                .ok_or(HistoryError::NoItem)
        })
    }

    /// A piece of image `image` of a message, from byte `offset` (a piece's `next`, or 0).
    pub fn image(&mut self, image: &str, offset: u32) -> Result<ChatImageChunk, HistoryError> {
        let number = image
            .rsplit_once('-')
            .and_then(|(_, number)| number.parse::<usize>().ok())
            .filter(|number| *number < MAX_IMAGE_INDEX && image.len() <= MAX_ID)
            .ok_or(HistoryError::NoImage)?;
        self.with_file(|index, file, _| {
            let at = shown_entry(index, image)
                .filter(|_| image.starts_with('i'))
                .ok_or(HistoryError::NoImage)?;
            let mut reader = Reader {
                index,
                file,
                fallback_at: fallback_at(index),
                read: 0,
            };
            let is_listed = reader.items(at, false)?.iter().any(|built| {
                matches!(&built.item.body, ItemBody::User { images, .. }
                    if images.iter().any(|listed| listed.id == image))
            });
            if !is_listed {
                return Err(HistoryError::NoImage);
            }
            let record = reader.record(at)?;
            let message = person_message(&record).ok_or(HistoryError::Changed)?;
            let block = message.images.get(number).ok_or(HistoryError::NoImage)?;
            image::chunk(&image::usable(block)?, offset)
        })
    }
}

/// The shown entry an id names.
fn shown_entry(index: &Index, id: &str) -> Option<u32> {
    let at = entry_of(index, id)?;
    index.shown.binary_search(&at).is_ok().then_some(at)
}

fn own_text(body: &ItemBody) -> Option<String> {
    match body {
        ItemBody::User { text, .. }
        | ItemBody::Assistant { text, .. }
        | ItemBody::Thinking { text, .. } => Some(text.clone()),
        ItemBody::Tool(call) => call.output.clone(),
        _ => None,
    }
}

fn text_page(text: &str, offset: u32) -> Result<ItemTextPage, HistoryError> {
    let start = usize::try_from(offset).map_err(|_| HistoryError::BadOffset)?;
    if start > text.len() || !text.is_char_boundary(start) {
        return Err(HistoryError::BadOffset);
    }
    let piece = cut_bytes(&text[start..], ITEM_TEXT_PAGE_BYTES);
    let end = start + piece.len();
    Ok(ItemTextPage {
        text: piece.to_owned(),
        next: (end < text.len())
            .then(|| u32::try_from(end).ok())
            .flatten(),
    })
}
