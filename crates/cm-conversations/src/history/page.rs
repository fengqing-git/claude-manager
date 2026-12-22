//! A page of a transcript's items: the newest before a place in the file, read record by
//! record from there back, within the contract's limits on items and bytes and a bound on what
//! is read. Calls in a row share the group of the first, even when the run began on an earlier
//! page. A transcript the reader could not take whole ends, at its oldest, with a notice that
//! says what it left out.

use std::collections::BTreeMap;

use cm_chat_proto::limits::encoded_len;
use cm_chat_proto::{ChatItem, ItemBody, notice};
use jiff::Timestamp;

use super::MAX_WINDOW;
use super::agent;
use super::cursor::Address;
use super::error::HistoryError;
use super::index::Index;
use super::item::{Built, Reader, drafts_of};
use super::lines::Bytes;
use super::storage::Storage;

/// Bytes of records one page may read: as much as the whole of a transcript a read takes in.
const MAX_PAGE_READ: u64 = MAX_WINDOW;
pub(crate) const PARTIAL_ID: &str = "history-partial";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) items: usize,
    pub(crate) bytes: usize,
    /// Subagent files looked into, newest call first, as history.py's `MAX_AGENT_RUNS`.
    pub(crate) agent_runs: usize,
}

#[derive(Debug)]
pub(crate) struct Collected {
    /// Oldest first.
    pub(crate) items: Vec<ChatItem>,
    /// More came before: the oldest item's place.
    pub(crate) earlier: Option<Address>,
    /// It took all the index has, and older bytes can be read.
    pub(crate) is_short: bool,
}

/// The time of items whose records, and those before them, say none: when the file was made,
/// which stays the same as it grows.
pub(crate) fn fallback_at(index: &Index) -> Timestamp {
    index
        .created
        .and_then(|created| Timestamp::try_from(created).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// `has_older`: the index begins where it does only until older bytes are read.
pub(crate) fn collect(
    index: &Index,
    file: &mut dyn Bytes,
    storage: Option<&Storage>,
    before: Option<Address>,
    limits: Limits,
    has_older: bool,
) -> Result<Collected, HistoryError> {
    let mut reader = Reader {
        index,
        file,
        fallback_at: fallback_at(index),
        read: 0,
    };
    let (shown, entries) = (&index.shown, &index.entries);
    let offset_of = |at: u32| entries[at as usize].offset;
    let (mut next, mut cut) = match before {
        None => (shown.len(), None),
        Some(address) => {
            let at = shown.partition_point(|entry| offset_of(*entry) < address.offset);
            match shown.get(at) {
                Some(entry) if offset_of(*entry) == address.offset => {
                    (at + 1, Some(address.position))
                }
                _ => (at, None),
            }
        }
    };
    let mut taken: Vec<Built> = Vec::new();
    let (mut bytes, mut agent_runs, mut is_full) = (0_usize, limits.agent_runs, false);
    'records: while next > 0 {
        if taken.len() == limits.items || (!taken.is_empty() && reader.read > MAX_PAGE_READ) {
            is_full = true;
            break;
        }
        next -= 1;
        let mut built = reader.items(shown[next], false)?;
        if let Some(position) = cut.take() {
            built.truncate(usize::from(position));
        }
        for mut item in built.into_iter().rev() {
            if taken.len() == limits.items {
                is_full = true;
                break 'records;
            }
            if let Some(storage) = storage
                && item.is_agent
                && agent_runs > 0
            {
                agent_runs -= 1;
                add_agent_run(&mut reader, storage, &mut item)?;
            }
            let size = encoded_len(&item.item).unwrap_or(usize::MAX);
            if !taken.is_empty() && bytes.saturating_add(size) > limits.bytes {
                is_full = true;
                break 'records;
            }
            bytes = bytes.saturating_add(size);
            taken.push(item);
        }
    }
    taken.reverse();
    let is_start = next == 0 && !is_full;
    let is_short = is_start && has_older;
    if is_short {
        // The run of calls it begins with may have begun before: it comes whole a page later.
        let run = taken
            .iter()
            .take_while(|item| item.run_call.is_some())
            .count();
        taken.drain(..run);
    }
    let oldest = taken.first().map(|item| Address {
        offset: item.offset,
        position: item.position,
    });
    group_runs(&mut reader, &mut taken, oldest)?;
    let mut items: Vec<ChatItem> = taken.into_iter().map(|built| built.item).collect();
    let mut earlier = if is_start && !has_older { None } else { oldest };
    if is_start && !has_older && index.skipped.is_partial() {
        if items.len() < limits.items {
            items.insert(0, partial_notice(index, items.first()));
        } else {
            earlier = Some(Address::START);
        }
    }
    Ok(Collected {
        items,
        earlier,
        is_short,
    })
}

fn add_agent_run(
    reader: &mut Reader<'_>,
    storage: &Storage,
    item: &mut Built,
) -> Result<(), HistoryError> {
    let ItemBody::Tool(call) = &mut item.item.body else {
        return Ok(());
    };
    if let Some(agent) = reader.agent_of(&call.call)? {
        call.detail = agent::run(storage, &agent).or(call.detail.take());
    }
    Ok(())
}

/// Each call in a run takes the first one's id as its group.
fn group_runs(
    reader: &mut Reader<'_>,
    items: &mut [Built],
    oldest: Option<Address>,
) -> Result<(), HistoryError> {
    let mut group: Option<String> = None;
    for (at, built) in items.iter_mut().enumerate() {
        let Some(call) = &built.run_call else {
            group = None;
            continue;
        };
        let shared = match (&group, at, oldest) {
            (Some(group), _, _) => group.clone(),
            (None, 0, Some(oldest)) => run_start(reader, oldest)?.unwrap_or_else(|| call.clone()),
            (None, _, _) => call.clone(),
        };
        if let ItemBody::Tool(tool) = &mut built.item.body {
            tool.group.clone_from(&shared);
        }
        group = Some(shared);
    }
    Ok(())
}

/// The call that begins the run of calls the item at `address` is in, which may be on an
/// earlier page.
fn run_start(reader: &mut Reader<'_>, address: Address) -> Result<Option<String>, HistoryError> {
    let index = reader.index;
    let (shown, entries) = (&index.shown, &index.entries);
    let Ok(here) = shown.binary_search_by_key(&address.offset, |at| entries[*at as usize].offset)
    else {
        return Ok(None);
    };
    let record = reader.record(shown[here])?;
    let drafts = drafts_of(index, &record, shown[here]);
    let mut first = usize::from(address.position).min(drafts.len());
    while first > 0 && drafts[first - 1].is_call() {
        first -= 1;
    }
    let mut start = None;
    if first == 0 {
        let mut before = here;
        while before > 0 {
            let entry = entries[shown[before - 1] as usize];
            if entry.tail_calls == 0 {
                break;
            }
            let position = entry.items - entry.tail_calls.min(entry.items);
            start = Some((before - 1, position));
            if position > 0 {
                break;
            }
            before -= 1;
        }
    }
    match start {
        Some((at, position)) => reader.call_at(shown[at], position),
        None => Ok(drafts.into_iter().nth(first).and_then(|draft| match draft {
            super::record::Draft::Tool { call, .. } => Some(call),
            _ => None,
        })),
    }
}

fn partial_notice(index: &Index, first: Option<&ChatItem>) -> ChatItem {
    let skipped = index.skipped;
    let params = BTreeMap::from([
        (notice::SKIPPED_BYTES.to_owned(), skipped.bytes.to_string()),
        (
            notice::SKIPPED_LINES.to_owned(),
            (skipped.long_lines + skipped.lost_records).to_string(),
        ),
    ]);
    ChatItem {
        id: PARTIAL_ID.to_owned(),
        order: 0,
        at: first.map_or_else(|| fallback_at(index), |item| item.at),
        fallback: None,
        body: ItemBody::Notice {
            code: notice::HISTORY_PARTIAL.to_owned(),
            params,
        },
    }
}
