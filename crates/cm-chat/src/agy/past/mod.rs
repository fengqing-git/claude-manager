//! A conversation's past, as viewers read it. `agy` tells it only whole, by saying everything once
//! more (`session/load`); it is read once, and pages are cut from what came of that.

mod cut;
mod matching;
pub(crate) mod reader;
mod times;
mod told;

use std::collections::BTreeMap;

use cm_chat_proto::limits::{MAX_PAGE_BYTES, MAX_PAGE_ITEMS, bound_text, cut_bytes};
use cm_chat_proto::{ChatItem, ItemBody, ItemTextPage};
use serde::{Deserialize, Serialize};

use super::plan::words_of;
use crate::conversation::items::Entry;
use crate::conversation::view::{SNAPSHOT_ROOM, item_bytes, shown_text};
use crate::conversation::{BlockKind, text_page};

pub use times::AgyTimes;
pub use told::{AgyPastRead, AgyPastReader};

/// Everything of a conversation up to when it was read, oldest first. As JSON it can be kept, for
/// when no program runs that could be asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyPast {
    pub turns: Vec<AgyTurn>,
}

/// What one message of the person's began, or something that went on behind; or, where that is
/// much, a part of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyTurn {
    /// Oldest first, `order` counting from 0. One that nobody knows the time of has that of the
    /// one before it, and where nobody knows any, the epoch's start.
    pub items: Vec<ChatItem>,
    /// The whole texts of the items that hold only a part of theirs, by the items' ids.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texts: BTreeMap<String, String>,
    /// Only items that changed since they were told, of whichever turns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_change: bool,
}

impl AgyTurn {
    /// Without what the daemon itself asked in between.
    pub(super) fn of<'a>(entries: impl Iterator<Item = &'a Entry>) -> Self {
        let mut turn = Self::default();
        for entry in entries.filter(|entry| !entry.is_own) {
            let mut item = entry.item.clone();
            if let Some(words) = words_of(&item.body) {
                // Whoever reads it here cannot say anything of it.
                item.body = words;
            }
            item.order = turn.items.len() as u64;
            if let Some(full) = &entry.full {
                turn.texts.insert(item.id.clone(), full.clone());
            }
            turn.items.push(item);
        }
        turn
    }
}

impl AgyTurn {
    /// What the model said and thought, as `hide` leaves it. The person's own words stay.
    pub fn hide_in_answers(&mut self, hide: impl Fn(&str) -> String) {
        for item in &mut self.items {
            let Some(kind) = BlockKind::of(&item.body) else {
                continue;
            };
            let (in_item, in_full) = kind.limits();
            let (ItemBody::Assistant {
                text, text_total, ..
            }
            | ItemBody::Thinking {
                text, text_total, ..
            }) = &mut item.body
            else {
                continue;
            };
            let Some(full) = self.texts.get_mut(&item.id) else {
                // All of it, or a start whose rest memory let go of.
                *text = cut_bytes(&hide(text), in_item).to_owned();
                continue;
            };
            let hidden = hide(full);
            let bounded = bound_text(&hidden, in_item, in_full);
            (*text, *text_total) = (bounded.text, bounded.total);
            if bounded.total.is_some() {
                *full = cut_bytes(&hidden, in_full).to_owned();
            } else {
                self.texts.remove(&item.id);
            }
        }
    }
}

/// A page of a conversation's past.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyPastPage {
    /// Oldest first, `order` counting from 0.
    pub items: Vec<ChatItem>,
    /// What [`AgyPast::page`] gives the page before this one by; none where the conversation began.
    pub earlier: Option<String>,
}

impl AgyPast {
    /// Takes a turn that is over ([`super::AgyEffects::over`]) behind the others, or in the place
    /// of what was known of it.
    pub fn take(&mut self, turn: AgyTurn) {
        if turn.is_change {
            self.change(turn);
            return;
        }
        let begins = |one: &AgyTurn| one.items.first().map(|item| item.id.clone());
        let id = begins(&turn);
        match self.turns.iter_mut().rev().find(|one| begins(one) == id) {
            Some(known) => {
                let mut texts = std::mem::take(&mut known.texts);
                *known = turn;
                // Memory may have let go of a text that is told no other way.
                texts.retain(|id, _| known.items.iter().any(|item| item.id == *id));
                texts.append(&mut known.texts);
                known.texts = texts;
            }
            None => self.turns.push(turn),
        }
    }

    /// Each of the items stays where and when it was, and says what it says now.
    fn change(&mut self, mut changed: AgyTurn) {
        for item in changed.items {
            let is_it = |known: &ChatItem| known.id == item.id;
            let mut turns = self.turns.iter_mut().rev();
            let place = turns.find_map(|turn| {
                let at = turn.items.iter().position(is_it)?;
                Some((turn, at))
            });
            let Some((turn, at)) = place else {
                continue;
            };
            // Memory may have let go of a text that is told no other way.
            if let Some(text) = changed.texts.remove(&item.id) {
                turn.texts.insert(item.id.clone(), text);
            }
            let known = &mut turn.items[at];
            (known.body, known.fallback) = (item.body, item.fallback);
        }
    }

    /// Up to `limit` items before the item `before`, or the newest; none where there is no such
    /// item.
    pub fn page(&self, before: Option<&str>, limit: Option<u32>) -> Option<AgyPastPage> {
        let limit = limit.unwrap_or(MAX_PAGE_ITEMS).clamp(1, MAX_PAGE_ITEMS) as usize;
        let mut older = self
            .turns
            .iter()
            .rev()
            .flat_map(|turn| turn.items.iter().rev());
        if let Some(before) = before {
            older.by_ref().find(|item| item.id == before)?;
        }
        let mut items: Vec<ChatItem> = Vec::new();
        let mut bytes = SNAPSHOT_ROOM;
        let mut has_more = false;
        for item in older {
            let size = item_bytes(item);
            if items.len() >= limit || (bytes + size > MAX_PAGE_BYTES && !items.is_empty()) {
                has_more = true;
                break;
            }
            bytes += size;
            items.push(item.clone());
        }
        items.reverse();
        for (item, order) in items.iter_mut().zip(0..) {
            item.order = order;
        }
        let earlier = items.first().filter(|_| has_more);
        Some(AgyPastPage {
            earlier: earlier.map(|item| item.id.clone()),
            items,
        })
    }

    pub fn item(&self, id: &str) -> Option<&ChatItem> {
        self.find(id).map(|(_, item)| item)
    }

    /// The whole text of item `id` from `offset` on; none of an item without one.
    pub fn text(&self, id: &str, offset: u32) -> Option<ItemTextPage> {
        let (turn, item) = self.find(id)?;
        let whole = turn.texts.get(id).map(String::as_str);
        Some(text_page(whole.or_else(|| shown_text(&item.body))?, offset))
    }

    /// About how much it holds.
    pub fn approx_bytes(&self) -> usize {
        let of_turn = |turn: &AgyTurn| {
            let texts = turn.texts.iter().map(|(id, text)| id.len() + text.len());
            turn.items
                .iter()
                .map(item_bytes)
                .chain(texts)
                .sum::<usize>()
        };
        self.turns.iter().map(of_turn).sum()
    }

    fn find(&self, id: &str) -> Option<(&AgyTurn, &ChatItem)> {
        self.turns.iter().rev().find_map(|turn| {
            let item = turn.items.iter().find(|item| item.id == id)?;
            Some((turn, item))
        })
    }
}
