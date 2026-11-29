//! What a conversation's earlier runners knew of the whole texts of replies and thinking they
//! let go (stage2.md, 放掉的全文), for `chat.itemText` after a rebuild (執行者當掉後的重建): a
//! runner that ends under its conversation first lets go of every whole text it still holds,
//! then hands on each item, its text aside, with what finds that text in Claude Code's record.
//! The ids viewers were given then read the same pages; one the rebuilt runner gives again is
//! its own. A runner that panicked hands on nothing: its ids read as after a restart.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

use cm_chat::conversation::{Conversation, ItemText, LetGo};
use cm_proto::chat::limits::KEPT_ITEMS;
use cm_proto::chat::{ChatItem, ChatItemsQuery, ChatRef, ItemBody, ItemTextQuery};

/// A reply's or thinking's whole text an earlier runner let go.
#[derive(Debug, Clone)]
pub(crate) struct EarlierText {
    /// The item as its viewers knew it, without its text.
    item: ChatItem,
    let_go: LetGo,
}

/// The texts of the conversation's earlier runners, the newest last.
#[derive(Debug, Default)]
pub(crate) struct EarlierTexts {
    kept: Mutex<VecDeque<EarlierText>>,
}

impl EarlierTexts {
    /// Keeps what a runner that ended handed on, in place of what an earlier one kept under
    /// the same ids.
    pub(crate) fn keep(&self, texts: Vec<EarlierText>) {
        if texts.is_empty() {
            return;
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|kept| !texts.iter().any(|text| text.item.id == kept.item.id));
        kept.extend(texts);
        while kept.len() > KEPT_ITEMS {
            kept.pop_front();
        }
    }

    pub(crate) fn item(&self, id: &str) -> Option<ChatItem> {
        self.find(id, |text| text.item.clone())
    }

    pub(crate) fn text(&self, id: &str) -> Option<ItemText> {
        self.find(id, |text| ItemText::InRecord(text.let_go.clone()))
    }

    fn find<T>(&self, id: &str, give: impl FnOnce(&EarlierText) -> T) -> Option<T> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.iter().rev().find(|text| text.item.id == id).map(give)
    }
}

/// Lets go of every whole text `conversation` holds, the one still streaming aside; what knows
/// each reply's and thinking's again, oldest first.
pub(crate) fn let_go_all(conversation: &mut Conversation, chat: &ChatRef) -> Vec<EarlierText> {
    conversation.drop_full_texts();
    let mut texts = Vec::new();
    let mut cursor = format!("o{}", u64::MAX);
    loop {
        let page = conversation.items_before(&ChatItemsQuery {
            chat: chat.clone(),
            cursor,
            limit: None,
        });
        let mut found = Vec::new();
        for mut item in page.items {
            let text = match &mut item.body {
                ItemBody::Assistant {
                    text,
                    text_total: Some(_),
                    ..
                }
                | ItemBody::Thinking {
                    text,
                    text_total: Some(_),
                    ..
                } => text,
                _ => continue,
            };
            text.clear();
            let query = ItemTextQuery {
                chat: chat.clone(),
                item: item.id.clone(),
                offset: 0,
            };
            if let Some(ItemText::InRecord(let_go)) = conversation.find_item_text(&query) {
                found.push(EarlierText { item, let_go });
            }
        }
        found.append(&mut texts);
        texts = found;
        match page.earlier {
            Some(earlier) => cursor = earlier,
            None => return texts,
        }
    }
}

#[cfg(test)]
mod tests {
    use cm_chat::conversation::{BlockKind, TextPrint};
    use cm_proto::chat::Timestamp;

    use super::*;

    fn text(id: &str, words: &str) -> EarlierText {
        EarlierText {
            item: ChatItem {
                id: id.to_owned(),
                order: 0,
                at: Timestamp::UNIX_EPOCH,
                fallback: None,
                body: ItemBody::Assistant {
                    text: String::new(),
                    text_total: Some(1),
                    is_streaming: false,
                },
            },
            let_go: LetGo {
                print: TextPrint::new(BlockKind::Text, words),
                after: None,
            },
        }
    }

    fn bytes_of(texts: &EarlierTexts, id: &str) -> Option<usize> {
        match texts.text(id)? {
            ItemText::InRecord(let_go) => Some(let_go.print.bytes()),
            ItemText::Page(_) => None,
        }
    }

    #[test]
    fn a_later_runner_s_text_takes_the_place_of_an_earlier_one_under_the_same_id() {
        let texts = EarlierTexts::default();
        texts.keep(vec![
            text("text-t1-0.1", "first"),
            text("text-t2-0.1", "two"),
        ]);
        texts.keep(vec![text("text-t1-0.1", "again, longer")]);
        assert_eq!(bytes_of(&texts, "text-t1-0.1"), Some("again, longer".len()));
        assert_eq!(bytes_of(&texts, "text-t2-0.1"), Some(3));
        assert!(texts.item("text-t3-0.1").is_none());
        let many = (0..KEPT_ITEMS + 5)
            .map(|at| text(&format!("text-m{at}-0.1"), "x"))
            .collect();
        texts.keep(many);
        assert!(texts.item("text-t2-0.1").is_none(), "the oldest go first");
        assert!(
            texts
                .item(&format!("text-m{}-0.1", KEPT_ITEMS + 4))
                .is_some()
        );
    }
}
