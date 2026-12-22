//! The records on a conversation's current line, as `history.py`'s `active_branch`: back from
//! the last message through each record's parent. A rewind leaves the records it went back
//! past in the file; a reply whose blocks were written side by side, each with its own
//! parent, stays whole by its message id. Unlike there, the line does not end at a summary
//! (`/compact`) that names a message Claude Code never wrote down: it goes on from the last one
//! before it.

use std::collections::{HashMap, HashSet};

use super::index::{Entry, Key};

/// The entries shown, oldest first: every one when no message has a uuid to follow.
pub(crate) fn shown(
    entries: &[Entry],
    parents: &HashMap<Key, Option<Key>>,
    summarized: &HashMap<Key, Key>,
    leaf: Option<Key>,
) -> Vec<u32> {
    let mut line = HashSet::new();
    let mut key = leaf;
    while let Some(at) = key {
        if !line.insert(at) {
            break;
        }
        key = match parents.get(&at).copied().flatten() {
            Some(parent) if !parents.contains_key(&parent) => summarized.get(&at).copied(),
            parent => parent,
        };
    }
    let is_on = |entry: &Entry| entry.uuid.is_some_and(|uuid| line.contains(&uuid));
    let replies: HashSet<Key> = entries
        .iter()
        .filter(|entry| entry.items > 0 && is_on(entry))
        .filter_map(|entry| entry.message)
        .collect();
    (0..entries.len())
        .filter(|at| {
            let entry = &entries[*at];
            entry.items > 0
                && (leaf.is_none()
                    || is_on(entry)
                    || entry.message.is_some_and(|id| replies.contains(&id)))
        })
        .filter_map(|at| u32::try_from(at).ok())
        .collect()
}
