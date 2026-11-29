//! Where memory's items end and Claude Code's record goes on (`stage2.md`, 列表與歷史). Pages of
//! `chat.items` come from memory first; once it has no older ones the service reads the record,
//! from the boundary this gives. A conversation that takes up a saved session starts with the
//! record's last page. Once memory let older items go, it pages only from the oldest message of
//! the person's that the record names, so that nothing comes from both.

use cm_chat_proto::ItemBody;

use super::Conversation;
use super::items::Entry;

/// Where the record goes on from, past the oldest item memory gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryBoundary {
    /// Memory holds the whole conversation.
    None,
    /// All of the record is older than what memory holds: its last page comes next.
    Latest,
    /// What the record holds before the person's message `reference` (its `user_ref`), which is
    /// memory's item `item`.
    Before { item: String, reference: String },
}

fn is_user(entry: &&Entry) -> bool {
    matches!(entry.item.body, ItemBody::User { .. })
}

impl Conversation {
    /// Where `chat.items` goes on in Claude Code's record once memory's pages, which end with
    /// `earlier: None`, have run out.
    pub fn history_boundary(&self) -> HistoryBoundary {
        if let Some(successor) = &self.successor {
            return successor.history_boundary();
        }
        let before = |entry: &Entry| {
            entry
                .reference
                .as_ref()
                .map(|reference| HistoryBoundary::Before {
                    item: entry.item.id.clone(),
                    reference: reference.clone(),
                })
        };
        if self.items.has_dropped() {
            let named = self
                .items
                .iter()
                .filter(is_user)
                .find(|entry| entry.reference.is_some());
            return named.and_then(before).unwrap_or(HistoryBoundary::None);
        }
        if !self.has_past {
            return HistoryBoundary::None;
        }
        // Until the oldest message here is named in the record, the record is all older.
        match self.items.iter().find(is_user) {
            Some(entry) => before(entry).unwrap_or(HistoryBoundary::Latest),
            None => HistoryBoundary::Latest,
        }
    }

    /// The oldest `order` memory's pages give: older items are the record's to give.
    pub(super) fn memory_floor(&self) -> u64 {
        if !self.items.has_dropped() {
            return 0;
        }
        match self.history_boundary() {
            HistoryBoundary::Before { item, .. } => {
                self.items.get(&item).map_or(0, |entry| entry.item.order)
            }
            _ => 0,
        }
    }
}
