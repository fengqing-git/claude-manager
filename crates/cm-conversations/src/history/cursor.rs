//! Cursors for `chat.items`: the place in the file of the oldest item a page holds, so the
//! next page is what came before it whatever the file gained since. A cursor names the file
//! and the part of it read, and is refused for any other.

use super::error::HistoryError;
use super::index::Index;

const PREFIX: &str = "h1";
const MAX_CURSOR: usize = 64;

/// Where an item is: its record's start, and its place among the record's items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Address {
    pub(crate) offset: u64,
    pub(crate) position: u16,
}

impl Address {
    /// Before every item.
    pub(crate) const START: Self = Self {
        offset: 0,
        position: 0,
    };
}

fn mark(index: &Index) -> u64 {
    index.file.mark() ^ index.start.rotate_left(17)
}

pub(crate) fn encode(index: &Index, address: Address) -> String {
    format!(
        "{PREFIX}.{:x}.{}.{}",
        mark(index),
        address.offset,
        address.position
    )
}

pub(crate) fn parse(index: &Index, cursor: &str) -> Result<Address, HistoryError> {
    if cursor.len() > MAX_CURSOR {
        return Err(HistoryError::BadCursor);
    }
    let mut parts = cursor.split('.');
    let (Some(PREFIX), Some(file), Some(offset), Some(position), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Err(HistoryError::BadCursor);
    };
    let is_digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit());
    if !is_digits(file) || !is_digits(offset) || !is_digits(position) {
        return Err(HistoryError::BadCursor);
    }
    let file = u64::from_str_radix(file, 16).map_err(|_| HistoryError::BadCursor)?;
    let offset = offset.parse::<u64>().map_err(|_| HistoryError::BadCursor)?;
    let position = position
        .parse::<u16>()
        .map_err(|_| HistoryError::BadCursor)?;
    if file != mark(index) || offset > index.len {
        return Err(HistoryError::BadCursor);
    }
    Ok(Address { offset, position })
}
