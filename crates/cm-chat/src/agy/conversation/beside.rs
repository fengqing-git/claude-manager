//! Another program went on with the conversation, such as one in a terminal, which the program of
//! this engine knows nothing of: it is given no more, and the next one reads the conversation
//! anew. What was said there comes first, and then what the first one was to be given.

use std::collections::BTreeMap;

use cm_chat_proto::ItemBody;

use super::AgyConversation;
use crate::agy::kept::AgySaid;
use crate::agy::past::AgyTurn;
use crate::conversation::items::Entry;

const WRITTEN_BESIDE: &str = "agy_written_beside";
const WRITTEN_BESIDE_WORDS: &str = "这段对话在别处（例如终端）接着说过，那边说的已经读进来了。";

impl AgyConversation {
    pub(super) fn written_beside(&mut self) {
        let unread = self.sent.iter().filter(|sent| !sent.is_heard);
        let unread: Vec<String> = unread.map(|sent| sent.kept.id.clone()).collect();
        let was_empty = self.handed.is_empty();
        self.lose_link();
        self.link.is_written_beside = true;
        if was_empty && !self.handed.is_empty() {
            self.is_refused = true;
            for entry in &mut self.handed {
                // No program was gone with it.
                entry.in_vain = entry.in_vain.saturating_sub(1);
            }
        }
        let unread: Vec<AgySaid> = self
            .said
            .iter()
            .filter(|said| unread.contains(&said.id))
            .cloned()
            .collect();
        for mut said in unread {
            said.never_read();
            // One that was stopped goes no more.
            said.is_unheard = said.turn.is_none();
            self.keep_said(said);
        }
    }

    /// How many of `turns`, as they were just read, end with the last one that is known here.
    pub(super) fn known_until(&self, turns: &[Vec<Entry>]) -> usize {
        let is_known = |entry: &Entry| self.items.contains(&entry.item.id);
        let last = turns.iter().rposition(|turn| turn.iter().any(is_known));
        last.map_or(0, |at| at + 1)
    }

    /// What was said there. The message that stood in the conversation already goes behind it:
    /// where it stood is said what happened.
    pub(super) fn add_beside(&mut self, turns: Vec<Vec<Entry>>) {
        if turns.is_empty() {
            return;
        }
        let words = Some(WRITTEN_BESIDE_WORDS.to_owned());
        match self.again.take() {
            Some((row, _)) if self.items.contains(&row) => self.change_item(&row, |entry| {
                entry.item.body = ItemBody::Notice {
                    code: WRITTEN_BESIDE.to_owned(),
                    params: BTreeMap::new(),
                };
                entry.item.fallback = words;
                entry.reference = None;
            }),
            _ => self.add_told_notice(WRITTEN_BESIDE, BTreeMap::new(), words),
        }
        let told = turns.iter().map(|turn| AgyTurn::of(turn.iter()));
        self.out.over.extend(told);
        self.add_read(turns.into_iter());
    }
}
